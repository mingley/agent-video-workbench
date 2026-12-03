//! Timed on-screen text from bounded samples of a managed original.
use super::{clock, duration, invalid, observed_frame, seconds, time};
use crate::{
    Result, analysis, color, discovery, media,
    process::{self, Control},
    store::Store,
    workflow,
};
use agentcut_core::{Asset, Project, RoundingMode};
use agentcut_render::FfmpegBackend;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Index {
    pub asset_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub sample_every_ms: u32,
    #[serde(default = "english")]
    pub language: String,
}
pub(crate) fn english() -> String {
    "eng".into()
}

pub(super) fn validate_index(q: &Index, asset: &Asset) -> Result<()> {
    clock(asset)?;
    color::source_filter(asset)?;
    let language = &q.language;
    if asset.metadata.video.is_none()
        || q.start_ms < 0
        || q.end_ms <= q.start_ms
        || q.end_ms > duration(asset)?
        || q.end_ms - q.start_ms > 300_000
        || !(250..=60_000).contains(&q.sample_every_ms)
        || (q.end_ms - q.start_ms - 1) / i64::from(q.sample_every_ms) >= 64
    {
        return Err(invalid(
            "screen-text needs a video window of at most five minutes and 1..64 samples spaced 250..60000 ms apart",
        ));
    }
    if language.is_empty()
        || language.len() > 32
        || !language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(invalid(
            "screen-text language must be one installed Tesseract language name",
        ));
    }
    Ok(())
}

pub(crate) fn engine(language: &str, control: &mut dyn Control) -> Result<(PathBuf, Value)> {
    let run = |arg: &str, control: &mut dyn Control| {
        process::run(
            Command::new("tesseract").arg(arg),
            Duration::from_secs(10),
            control,
        )
        .map_err(|e| invalid(format!("local Tesseract is unavailable: {e}")))
    };
    let output = run("--list-langs", control)?;
    let list = String::from_utf8_lossy(&output.stdout);
    let dir = list
        .lines()
        .next()
        .and_then(|s| s.split('"').nth(1))
        .map(PathBuf::from)
        .ok_or_else(|| invalid("Tesseract did not identify its trained-data directory"))?;
    if !list.lines().skip(1).any(|l| l.trim() == language) {
        return Err(invalid(format!(
            "Tesseract language {language} is unavailable"
        )));
    }
    let model = dir.join(format!("{language}.traineddata"));
    let version = run("--version", control)?;
    Ok((
        dir,
        json!({"engine":String::from_utf8_lossy(&version.stdout).lines().next(),"language":language,
        "modelSha256":media::hash_file_controlled(&model,control)?,"adapterVersion":1}),
    ))
}

pub(crate) fn index(
    q: &Index,
    asset: &Asset,
    source: &Path,
    scratch: &Path,
    backend: &FfmpegBackend,
    model_dir: &Path,
    control: &mut dyn Control,
) -> Result<Value> {
    let clock = clock(asset)?;
    let geometry = color::source_filter(asset)?;
    let mut filters = vec![
        "trim=end_frame=1".to_string(),
        "showinfo@sample0=checksum=0".to_string(),
    ];
    if !geometry.is_empty() {
        filters.push(geometry);
    }
    filters.push("scale=w='min(1600,iw)':h='min(1200,ih)':force_original_aspect_ratio=decrease,setsar=1,format=gray".into());
    let filter = filters.join(",");
    let image = scratch.join("screen.png");
    let mut samples = Vec::new();
    let mut missing = Vec::new();
    let mut previous: Option<(String, String)> = None;
    for wanted in (q.start_ms..q.end_ms).step_by(q.sample_every_ms as usize) {
        let out = process::run(
            Command::new(backend.ffmpeg_path())
                .args([
                    "-nostdin",
                    "-v",
                    "info",
                    "-xerror",
                    "-copyts",
                    "-threads",
                    "1",
                    "-protocol_whitelist",
                    "file",
                    "-ss",
                    &seconds(workflow::time(wanted)),
                    "-noautorotate",
                    "-i",
                ])
                .arg(source)
                .args([
                    "-map",
                    &format!("0:{}", clock.stream),
                    "-filter_threads",
                    "1",
                    "-vf",
                    &filter,
                    "-frames:v",
                    "1",
                    "-threads",
                    "1",
                    "-update",
                    "1",
                ])
                .arg(&image),
            Duration::from_secs(60),
            control,
        )?;
        if !image.exists() {
            missing.push(wanted);
            continue;
        }
        let (pts, base) = observed_frame(&out.stderr, 0)?;
        let actual = time(pts, base).checked_sub(clock.origin)?;
        if actual.checked_cmp(workflow::time(wanted))?.is_lt() {
            return Err(invalid("screen-text sample precedes request"));
        }
        if actual.checked_cmp(workflow::time(q.end_ms))?.is_ge() {
            std::fs::remove_file(&image)?;
            missing.push(wanted);
            continue;
        }
        let hash = media::hash_file_controlled(&image, control)?;
        let text = match &previous {
            Some((prior, text)) if *prior == hash => text.clone(),
            _ => {
                let o = process::run(
                    Command::new("tesseract")
                        .env("OMP_THREAD_LIMIT", "1")
                        .arg(&image)
                        .args(["stdout", "--tessdata-dir"])
                        .arg(model_dir)
                        .args(["-l", &q.language, "--psm", "11"]),
                    Duration::from_secs(45),
                    control,
                )?;
                let text = std::str::from_utf8(&o.stdout)
                    .map_err(|_| invalid("invalid OCR text encoding"))?
                    .trim();
                if text.len() > 16_384 {
                    return Err(invalid("OCR sample exceeds 16 KiB"));
                }
                text.to_owned()
            }
        };
        samples.push(json!({"requestedMs":wanted,"sourceTime":actual,"sourceTimeMs":actual.rescale_to(workflow::time(0).rate,RoundingMode::Nearest)?.value,
            "text":text}));
        previous = Some((hash, text));
        std::fs::remove_file(&image)?;
    }
    Ok(
        json!({"assetId":q.asset_id,"samples":samples,"missedSamplesMs":missing,"coverage":"sampled"}),
    )
}

pub fn validate(q: &Index, project: &Project) -> Result<()> {
    validate_index(q, project.require_asset(&q.asset_id)?)
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Coalesce adjacent matching observations so a persistent slide occupies one result.
/// A missed sample or a different slide can split two occurrences.
fn matching_runs<'a>(samples: &'a [Value], needle: &str, step: u32) -> Result<Vec<&'a [Value]>> {
    let mut runs = Vec::new();
    let mut begin = None;
    let mut previous = None;
    for (i, sample) in samples.iter().enumerate() {
        let at = sample["requestedMs"]
            .as_i64()
            .ok_or_else(|| invalid("screen-text sample missing requested time"))?;
        let text = sample["text"]
            .as_str()
            .ok_or_else(|| invalid("screen-text sample missing text"))?;
        let matched = normalized(text).contains(needle);
        if (!matched || previous != at.checked_sub(i64::from(step)))
            && let Some(start) = begin.take()
        {
            runs.push(&samples[start..i]);
        }
        if matched {
            begin.get_or_insert(i);
        }
        previous = Some(at);
    }
    if let Some(start) = begin {
        runs.push(&samples[start..]);
    }
    Ok(runs)
}

pub fn search(
    root: &Path,
    path: &Path,
    backend: &FfmpegBackend,
    query: &str,
    requested: &[String],
    limit: u32,
) -> Result<Value> {
    let needle = normalized(query);
    if needle.is_empty() || query.len() > 512 || requested.len() > 32 || !(1..=100).contains(&limit)
    {
        return Err(invalid(
            "screen-search needs a query of 1..512 bytes, up to 32 index jobs and limit 1..100",
        ));
    }
    let store = Store::open_reader(root)?;
    let project = store.project()?;
    let mut ids = requested.to_vec();
    let mut omitted_indexes = false;
    if ids.is_empty() {
        let mut stmt=store.conn.prepare("SELECT id FROM jobs WHERE state='succeeded' AND json_extract(input,'$.analysis.task.kind')='screen-text' ORDER BY rowid DESC LIMIT 33")?;
        ids = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        omitted_indexes = ids.len() > 32;
        ids.truncate(32);
    }
    let dir = media::project_directory(root, "analysis")?;
    let mut coverage = Vec::new();
    let mut matches = Vec::new();
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for id in &ids {
        let job = store.job(id)?;
        let Some(analysis::Task::ScreenText(q)) = job
            .input
            .as_ref()
            .and_then(|i| i.analysis.as_ref())
            .map(|a| &a.task)
        else {
            return Err(invalid("screen-search requires screen-text job IDs"));
        };
        let result = job
            .result
            .as_ref()
            .filter(|_| job.state == "succeeded")
            .ok_or_else(|| invalid("screen-text index has not succeeded"))?;
        let key = result["analysisKey"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| invalid("invalid screen-text analysis key"))?;
        let bucket = dir.join(key);
        if !std::fs::symlink_metadata(&bucket)?.file_type().is_dir() {
            return Err(invalid("invalid screen-text cache directory"));
        }
        let file = bucket.join("result.json");
        media::regular_file(&file, "screen-text index")?;
        let bytes = crate::json::read_bytes(&file)?;
        use sha2::{Digest, Sha256};
        if result["sha256"] != format!("{:x}", Sha256::digest(&bytes)) {
            return Err(invalid("screen-text index bytes changed"));
        }
        let report: Value = crate::json::parse(&bytes)?;
        if report["task"] != serde_json::to_value(analysis::Task::ScreenText(q.clone()))?
            || report["analysisKey"] != key
        {
            return Err(invalid("screen-text index does not match its job"));
        }
        let asset = project.asset(&q.asset_id);
        if asset.is_none()
            || report["sourceSha256"].as_str().is_none()
            || asset.and_then(|a| a.fingerprint.sha256.as_deref())
                != report["sourceSha256"].as_str()
        {
            coverage.push(json!({"jobId":id,"assetId":q.asset_id,"status":"source-changed"}));
            continue;
        }
        let end = duration(asset.expect("verified source"))?;
        let samples = report["data"]["samples"]
            .as_array()
            .ok_or_else(|| invalid("screen-text samples missing"))?;
        coverage.push(json!({"jobId":id,"assetId":q.asset_id,"startMs":q.start_ms,"endMs":q.end_ms,"sampleEveryMs":q.sample_every_ms,"samples":samples.len(),"missedSamplesMs":report["data"]["missedSamplesMs"],"status":"sampled"}));
        for group in matching_runs(samples, &needle, q.sample_every_ms)? {
            let s = &group[0];
            let last = &group[group.len() - 1];
            let at = s["sourceTimeMs"]
                .as_i64()
                .ok_or_else(|| invalid("screen-text sample missing time"))?;
            if !seen.insert((q.asset_id.clone(), s["sourceTime"].to_string())) {
                continue;
            }
            count += 1;
            if matches.len() < limit as usize {
                matches.push(json!({"assetId":q.asset_id,"sourceSha256":report["sourceSha256"],"sourceTime":s["sourceTime"],"sourceTimeMs":at,
                    "lastObservedMs":last["sourceTimeMs"],"matchingSamples":group.len(),"text":s["text"],"jobId":id,
                    "previewRequest":discovery::preview(&project,path,backend,&q.asset_id,(at-1000).max(0),(at+1000).min(end))?}));
            }
        }
    }
    Ok(
        json!({"revision":project.revision,"query":query,"matches":matches,"totalMatches":count,"indexes":coverage,"moreIndexesAvailable":omitted_indexes}),
    )
}
