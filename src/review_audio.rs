//! Sample-clocked listening excerpts from a queued render's verified master.
use crate::{
    Error, Result, chapters, compare, media, pcm,
    process::{self, Uncontrolled},
    store::Store,
};
use agentcut_core::{RationalRate, RationalTime};
use agentcut_render::FfmpegBackend;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{ops::Range, path::Path, process::Command, time::Duration};

const MAX_MS: u32 = 5000;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioRange {
    pub start_ms: u32,
    #[schemars(range(min = 1, max = 5000))]
    pub duration_ms: u32,
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

fn validate(ranges: &[AudioRange]) -> Result<()> {
    if !(1..=8).contains(&ranges.len()) {
        return Err(invalid("review-audio requires 1 to 8 output ranges"));
    }
    let mut total = 0_u64;
    for range in ranges {
        if range.duration_ms == 0 || range.start_ms.checked_add(range.duration_ms).is_none() {
            return Err(invalid(
                "audio range must have a positive duration and a representable end",
            ));
        }
        total += u64::from(range.duration_ms);
    }
    if total > u64::from(MAX_MS) {
        return Err(invalid("review-audio ranges may total at most 5000 ms"));
    }
    Ok(())
}

pub(crate) fn master_format(verification: &Value) -> Result<(pcm::Format, u64)> {
    let streams = verification["probe"]["streams"]
        .as_array()
        .ok_or_else(|| invalid("master stream verification is unavailable"))?;
    let mut audio = streams.iter().filter(|s| s["codec_type"] == "audio");
    let stream = audio
        .next()
        .ok_or_else(|| invalid("the verified master has no audio stream"))?;
    if audio.next().is_some() {
        return Err(invalid("the master has multiple audio streams"));
    }
    let rate = stream["sample_rate"]
        .as_str()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1_000..=96_000).contains(v))
        .ok_or_else(|| invalid("unsupported master audio sample rate"))?;
    let channels = match (
        stream["channels"].as_u64(),
        stream["channel_layout"].as_str(),
    ) {
        (Some(1), Some("mono")) => 1,
        (Some(2), Some("stereo")) => 2,
        _ => {
            return Err(invalid(
                "review-audio requires a verified mono or stereo master",
            ));
        }
    };
    let end = chapters::parse_integer(&stream["duration_ts"])
        .and_then(|v| u64::try_from(v).ok())
        .filter(|end| *end > 0)
        .ok_or_else(|| invalid("verified master audio duration is unavailable"))?;
    if stream["time_base"] != format!("1/{rate}")
        || chapters::parse_integer(&stream["start_pts"]) != Some(0)
    {
        return Err(invalid(
            "master audio needs a verified zero-based sample clock",
        ));
    }
    Ok((pcm::Format { rate, channels }, end))
}

fn windows(
    ranges: &[AudioRange],
    rate: u32,
    audio_end: u64,
    video_duration: RationalTime,
) -> Result<Vec<Range<u64>>> {
    let clock = RationalRate::frames(1000)?;
    // Keep samples whose timestamps fall in the requested half-open interval.
    let sample = |ms| (u64::from(ms) * u64::from(rate)).div_ceil(1000);
    ranges
        .iter()
        .map(|r| {
            let end = r.start_ms + r.duration_ms; // checked by validate
            let window = sample(r.start_ms)..sample(end);
            if RationalTime::new(i64::from(end), clock)
                .checked_cmp(video_duration)?
                .is_gt()
                || window.end > audio_end
            {
                return Err(invalid("audio range is outside the frozen output"));
            }
            Ok(window)
        })
        .collect()
}

fn extract(
    master: &Path,
    format: pcm::Format,
    windows: &[Range<u64>],
    backend: &FfmpegBackend,
) -> Result<process::Output> {
    let start = windows.iter().map(|r| r.start).min().unwrap();
    let end = windows.iter().map(|r| r.end).max().unwrap();
    let selected = windows
        .iter()
        .map(|r| format!("lt(pts,{})*gt(pts+samples_n,{})", r.end, r.start))
        .collect::<Vec<_>>()
        .join("+");
    // Decode AAC from its original priming state. A late seek can land on the
    // exact PTS but change the decoded samples. Only selected audio packets
    // cross the pipes, and atrim stops the decoder after the latest selection.
    let filter = format!(
        "asettb=1/{},atrim=start_pts={start}:end_pts={end},aselect='{selected}'",
        format.rate
    );
    process::run(
        Command::new(backend.ffmpeg_path())
            .args([
                "-nostdin",
                "-nostats",
                "-v",
                "error",
                "-xerror",
                "-threads",
                "1",
                "-copyts",
                "-protocol_whitelist",
                "file",
                "-vn",
                "-sn",
                "-dn",
                "-i",
            ])
            .arg(master)
            .args([
                "-map",
                "0:a:0",
                "-af",
                &filter,
                "-c:a",
                "pcm_s16le",
                "-f",
                "tee",
                "[f=s16le]pipe:1|[f=framecrc]pipe:2",
            ]),
        Duration::from_secs(600),
        &mut Uncontrolled,
    )
}

fn assemble(
    output: &process::Output,
    format: pcm::Format,
    windows: &[Range<u64>],
) -> Result<Vec<u8>> {
    let align = usize::from(format.block_align());
    let mut raw = output.stdout.as_slice();
    let mut clips: Vec<Vec<u8>> = windows
        .iter()
        .map(|r| Vec::with_capacity((r.end - r.start) as usize * align))
        .collect();
    pcm::packets(
        output.stderr.as_bytes(),
        format,
        process::LOG_LIMIT as u64,
        &mut Uncontrolled,
        |pts, count, crc| {
            let pts = u64::try_from(pts).map_err(|_| invalid("invalid master audio timestamp"))?;
            let count =
                u64::try_from(count).map_err(|_| invalid("invalid master audio packet size"))?;
            let end = pts
                .checked_add(count)
                .ok_or_else(|| invalid("master audio timestamp overflow"))?;
            let bytes = usize::try_from(count)
                .ok()
                .and_then(|n| n.checked_mul(align))
                .ok_or_else(|| invalid("invalid master audio packet size"))?;
            let (packet, rest) = raw
                .split_at_checked(bytes)
                .ok_or_else(|| invalid("master audio packet is truncated"))?;
            raw = rest;
            let mut hash = adler2::Adler32::from_checksum(0);
            hash.write_slice(packet);
            if hash.checksum() != crc {
                return Err(invalid(
                    "master audio packet bytes differ from the clock audit",
                ));
            }
            for (window, clip) in windows.iter().zip(&mut clips) {
                let lo = pts.max(window.start);
                let hi = end.min(window.end);
                if lo < hi {
                    if lo != window.start + (clip.len() / align) as u64 {
                        return Err(invalid(
                            "audio samples within the requested range are missing or overlap",
                        ));
                    }
                    clip.extend_from_slice(
                        &packet[(lo - pts) as usize * align..(hi - pts) as usize * align],
                    );
                }
            }
            Ok(())
        },
    )?;
    if !raw.is_empty()
        || clips
            .iter()
            .zip(windows)
            .any(|(c, r)| c.len() / align != (r.end - r.start) as usize)
    {
        return Err(invalid(
            "decoded audio does not cover the requested samples",
        ));
    }
    Ok(clips.concat())
}

pub(crate) fn review(
    root: &Path,
    job_id: &str,
    ranges: &[AudioRange],
    backend: &FfmpegBackend,
) -> Result<(Value, Vec<u8>)> {
    validate(ranges)?;
    let root = root.canonicalize()?;
    let frozen = compare::artifact(&Store::open_reader(&root)?, &root, job_id)?;
    if frozen.identity["sequenceBinding"] != "job-input" {
        return Err(invalid(
            "audio review requires a queued render bound to its frozen sequence",
        ));
    }
    let sequence = frozen.snapshot.require_sequence(&frozen.sequence_id)?;
    let verification = &frozen.manifest["verification"];
    let video_duration = chapters::duration_from_verified_stream(sequence, verification)?;
    let (format, audio_end) = master_format(verification)?;
    let windows = windows(ranges, format.rate, audio_end, video_duration)?;
    let source = &frozen.identity["master"];
    let master = Path::new(
        source["path"]
            .as_str()
            .ok_or_else(|| invalid("verified master path is missing"))?,
    );
    let output = extract(master, format, &windows, backend)?;
    let wav = pcm::wav(&assemble(&output, format, &windows)?, format)?;
    if media::hash_file(master)? != source["sha256"] {
        return Err(invalid("master bytes changed during audio review"));
    }
    let mut offset = 0;
    let mut spans = Vec::with_capacity(ranges.len());
    for (r, w) in ranges.iter().zip(&windows) {
        let count = w.end - w.start;
        spans.push(
            json!({"startMs":r.start_ms,"durationMs":r.duration_ms,"masterStartSample":w.start,
            "masterEndSample":w.end,"wavStartSample":offset,"sampleCount":count}),
        );
        offset += count;
    }
    let metadata = json!({"kind":"review-audio","jobId":job_id,"artifactId":frozen.identity["artifactId"],
        "projectId":frozen.snapshot.project_id,"sequenceId":frozen.sequence_id,"revision":frozen.snapshot.revision,
        "source":{"role":"master","sha256":source["sha256"]},"sampleRateHz":format.rate,"channels":format.channels,
        "sampleCount":offset,"ranges":spans,"mimeType":"audio/wav","bytes":wav.len(),"sha256":format!("{:x}",Sha256::digest(&wav))});
    Ok((metadata, wav))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(start_ms: u32, duration_ms: u32) -> AudioRange {
        AudioRange {
            start_ms,
            duration_ms,
        }
    }

    #[test]
    fn half_open_ranges_use_native_sample_clock_and_both_boundaries() {
        let video = RationalTime::new(100, RationalRate::frames(1000).unwrap());
        assert_eq!(
            windows(&[ms(1, 2), ms(0, 1), ms(99, 1)], 44100, 4410, video).unwrap(),
            [45..133, 0..45, 4366..4410]
        );
        assert!(windows(&[ms(99, 1)], 44100, 4409, video).is_err());
        assert!(windows(&[ms(99, 2)], 44100, 9000, video).is_err());
        assert!(validate(&[ms(u32::MAX, 1)]).is_err());
        assert!(validate(&[ms(0, 2501), ms(0, 2500)]).is_err());
    }

    #[test]
    fn missing_ambiguous_or_unmapped_master_audio_is_rejected() {
        let stream = json!({"codec_type":"audio","time_base":"1/44100","start_pts":"0","duration_ts":"44100","sample_rate":"44100","channels":1,"channel_layout":"mono"});
        let verified = |streams: Value| json!({"probe":{"streams":streams}});
        let (fmt, end) = master_format(&verified(json!([stream]))).unwrap();
        assert_eq!((fmt.rate, fmt.channels, end), (44100, 1, 44100));
        assert!(master_format(&verified(json!([]))).is_err());
        assert!(master_format(&verified(json!([stream, stream]))).is_err());
        for (field, value) in [
            ("start_pts", json!(12)),
            ("time_base", json!("1/1000")),
            ("channel_layout", json!("5.1")),
            ("duration_ts", Value::Null),
        ] {
            let mut changed = stream.clone();
            changed[field] = value;
            assert!(master_format(&verified(json!([changed]))).is_err());
        }
    }

    #[test]
    fn sample_clock_and_checksum_must_match_each_selected_span() {
        let format = pcm::Format::MONO_16K;
        let headers = "#tb 0: 1/16000\n#media_type 0: audio\n#codec_id 0: pcm_s16le\n#sample_rate 0: 16000\n#channel_layout_name 0: mono\n";
        let output = |pts: u64, data: &[u8]| process::Output {
            stdout: data.to_vec(),
            stderr: format!("{headers}0,10,10,2,4,0x00000000\n0,{pts},{pts},2,4,0x00000000\n"),
        };
        let windows = [10..14, 11..12];
        assert_eq!(
            assemble(&output(12, &[0; 8]), format, &windows).unwrap(),
            [0; 10]
        );
        assert!(assemble(&output(13, &[0; 8]), format, &windows).is_err());
        assert!(assemble(&output(11, &[0; 8]), format, &windows).is_err());
        assert!(assemble(&output(12, &[0; 7]), format, &windows).is_err());
        assert!(assemble(&output(12, &[0; 9]), format, &windows).is_err());
        assert!(assemble(&output(12, &[1; 8]), format, &windows).is_err());
    }
}
