//! Locate candidate content defects on the verified output timeline.
use crate::{Error, Result, compare, delivery, media, process, store::Store, workflow};
use agentcut_core::RoundingMode;
use agentcut_render::FfmpegBackend;
use serde_json::{Value, json};
use std::{path::Path, process::Command, time::Duration};

pub(crate) fn default_min_ms() -> u32 {
    1000
}

fn intervals(log: &str, prefix: &str, end_ms: i64, minimum: u32) -> Result<Vec<(i64, i64)>> {
    let mut start = None;
    let mut found = Vec::new();
    for line in log.lines() {
        let Some((suffix, value)) = line.strip_prefix(prefix).and_then(|s| s.split_once('='))
        else {
            continue;
        };
        if !matches!(suffix, "start" | "end") {
            continue;
        }
        let seconds = value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s >= 0.0)
            .ok_or_else(|| Error::Invalid("invalid detector timestamp".into()))?;
        let ms = ((seconds * 1000.0).round() as i64).min(end_ms);
        if suffix == "start" {
            if start.replace(ms).is_some() {
                return Err(Error::Invalid("overlapping detector starts".into()));
            }
        } else {
            let from = start
                .take()
                .ok_or_else(|| Error::Invalid("detector end without start".into()))?;
            if ms - from >= i64::from(minimum) {
                found.push((from, ms));
            }
        }
    }
    if let Some(from) = start
        && end_ms - from >= i64::from(minimum)
    {
        found.push((from, end_ms));
    }
    Ok(found)
}

pub fn inspect(
    root: &Path,
    project_path: &Path,
    job_id: &str,
    minimum: u32,
    backend: &FfmpegBackend,
) -> Result<Value> {
    if !(100..=60_000).contains(&minimum) {
        return Err(Error::Invalid("minDurationMs must be 100..60000".into()));
    }
    let frozen = compare::artifact(&Store::open_reader(root)?, root, job_id)?;
    if frozen.identity["sequenceBinding"] != "job-input" {
        return Err(Error::Invalid("content-qc requires a queued render".into()));
    }
    let sequence = frozen.snapshot.require_sequence(&frozen.sequence_id)?;
    let duration = delivery::review_duration(sequence, &frozen.manifest)?;
    let end_ms = duration
        .rescale_to(workflow::time(0).rate, RoundingMode::Floor)?
        .value;
    let master = &frozen.identity["master"];
    let path = Path::new(
        master["path"]
            .as_str()
            .ok_or_else(|| Error::Invalid("missing verified master path".into()))?,
    );
    let streams = frozen.manifest["verification"]["probe"]["streams"]
        .as_array()
        .ok_or_else(|| Error::Invalid("verified render streams unavailable".into()))?;
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let audio_end = if audio.is_some() {
        let (format, samples) =
            crate::review_audio::master_format(&frozen.manifest["verification"])?;
        Some(
            i64::try_from(u128::from(samples) * 1000 / u128::from(format.rate))
                .map_err(|_| Error::Invalid("audio duration overflow".into()))?
                .min(end_ms),
        )
    } else {
        None
    };
    let seconds = f64::from(minimum) / 1000.0;
    let mut cmd = Command::new(backend.ffmpeg_path());
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(path)
    .args([
        "-map",
        "0:v:0",
        "-filter_threads",
        "1",
        "-vf",
        &format!(
            "blackdetect=d={seconds},freezedetect=n=-60dB:d={seconds},metadata=mode=print:file=-"
        ),
    ]);
    if audio.is_some() {
        cmd.args([
            "-map",
            "0:a:0",
            "-af",
            &format!("silencedetect=n=-50dB:d={seconds},ametadata=mode=print:file=-"),
        ]);
    }
    let output = process::run(
        cmd.args(["-f", "null", "-"]),
        Duration::from_secs(3600),
        &mut process::Uncontrolled,
    )?;
    let log = std::str::from_utf8(&output.stdout)
        .map_err(|_| Error::Invalid("invalid detector metadata".into()))?;
    let mut spans = Vec::new();
    for (kind, prefix, end) in [
        ("black", "lavfi.black_", Some(end_ms)),
        ("freeze", "lavfi.freezedetect.freeze_", Some(end_ms)),
        ("silence", "lavfi.silence_", audio_end),
    ] {
        if let Some(end) = end {
            spans.extend(
                intervals(log, prefix, end, minimum)?
                    .into_iter()
                    .map(|(a, b)| (a, b, kind)),
            );
        }
    }
    spans.sort_unstable();
    let mut findings = Vec::new();
    for &(start, end, kind) in spans.iter().take(200) {
        let media = if kind == "silence" {
            json!({"kind":"review-audio","project":project_path,"jobId":job_id,"ranges":[{"startMs":start,"durationMs":(end-start).min(5000)}]})
        } else {
            let frame = |ms: i64| {
                workflow::time(ms)
                    .rescale_to(sequence.frame_rate, RoundingMode::Floor)
                    .map(|t| t.value)
            };
            let first = frame(start)?;
            let last = frame(end - 1)?;
            if first == last {
                json!({"kind":"review-frame","project":project_path,"jobId":job_id,"atMs":start})
            } else {
                json!({"kind":"review-strip","project":project_path,"jobId":job_id,"frameIndices":[first,last]})
            }
        };
        findings.push(json!({"kind":kind,"startMs":start,"endMs":end,"reviewRequest":{"command":"agent-media","media":media}}));
    }
    if master["sha256"] != media::hash_file(path)? {
        return Err(Error::Invalid(
            "master changed during content checks".into(),
        ));
    }
    Ok(
        json!({"jobId":job_id,"revision":frozen.snapshot.revision,"masterSha256":master["sha256"],"minDurationMs":minimum,
        "silenceThresholdDb":-50,"freezeNoiseDb":-60,"audioScanned":audio.is_some(),"findings":findings,"totalFindings":spans.len(),
        "truncated":spans.len()>findings.len(),"interpretation":"Review candidates. Holds, fades and quiet passages may be intentional."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_freezes_and_short_gaps() {
        let log = "lavfi.black_start=0\nlavfi.black_end=0.1\nlavfi.black_start=1.2\nlavfi.freezedetect.freeze_start=1.4\n";
        assert_eq!(
            intervals(log, "lavfi.black_", 3000, 500).unwrap(),
            [(1200, 3000)]
        );
        assert_eq!(
            intervals(log, "lavfi.freezedetect.freeze_", 3000, 500).unwrap(),
            [(1400, 3000)]
        );
        assert!(intervals("lavfi.black_end=1", "lavfi.black_", 3000, 500).is_err());
    }
}
