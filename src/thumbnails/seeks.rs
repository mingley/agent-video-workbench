//! Plan bounded decode runs using the key packets found by MP4 demuxer seeks.
use super::{Review, seek_before};
use crate::process::{self, Uncontrolled};
use agentcut_render::FfmpegBackend;
use serde::Deserialize;
use std::{ops::Range, process::Command, time::Duration};

const NEARBY: i64 = 8;
const MAX_SPAN: i64 = 250;

#[derive(Deserialize)]
struct Packet {
    pts: i64,
    pos: String,
    flags: String,
}

#[derive(Deserialize)]
struct PacketReport {
    packets: Vec<Packet>,
}

fn anchors(json: &[u8], count: usize) -> Option<Vec<(u64, i64)>> {
    let report: PacketReport = serde_json::from_slice(json).ok()?;
    if report.packets.len() != count {
        return None;
    }
    report
        .packets
        .into_iter()
        .map(|packet| {
            if !packet.flags.starts_with('K') {
                return None;
            }
            Some((packet.pos.parse().ok()?, packet.pts))
        })
        .collect()
}

fn probe(review: &Review, indices: &[i64], backend: &FfmpegBackend) -> Option<Vec<(u64, i64)>> {
    let mut intervals = Vec::with_capacity(indices.len());
    for &index in indices {
        intervals.push(format!(
            "{}%+#1",
            seek_before(index, review.frame_rate).ok()?
        ));
    }
    let output = process::run(
        Command::new(backend.ffprobe_path())
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-select_streams",
                "v:0",
                "-read_intervals",
            ])
            .arg(intervals.join(","))
            .args([
                "-show_packets",
                "-show_entries",
                "packet=pts,pos,flags",
                "-of",
                "json",
            ])
            .arg(&review.video),
        Duration::from_secs(5),
        &mut Uncontrolled,
    )
    .ok()?;
    anchors(&output.stdout, indices.len())
}

fn partition(indices: &[i64], anchors: Option<&[(u64, i64)]>) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut start = 0;
    for i in 1..indices.len() {
        let nearby = indices[i] - indices[i - 1] <= NEARBY;
        let same_key = anchors.is_some_and(|a| a[i - 1] == a[i]);
        if indices[i] - indices[start] > MAX_SPAN || !(nearby || same_key) {
            groups.push(start..i);
            start = i;
        }
    }
    groups.push(start..indices.len());
    groups
}

/// Indices are sorted, distinct and nonempty. A probe is a performance hint.
/// Each returned frame still has to pass the decoder PTS check.
pub(super) fn plan(review: &Review, indices: &[i64], backend: &FfmpegBackend) -> Vec<Range<usize>> {
    let useful = indices
        .windows(2)
        .any(|pair| (NEARBY + 1..=MAX_SPAN).contains(&(pair[1] - pair[0])));
    let keys = if useful {
        probe(review, indices, backend)
    } else {
        None
    };
    partition(indices, keys.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_packets_only_bridge_bounded_ranges() {
        let frames = [0, 2, 30, 60, 200, 260, 900];
        let a = (48, 0);
        let b = (5100, 400);
        assert_eq!(
            partition(&frames, Some(&[a, a, a, b, b, b, b])),
            [0..3, 3..6, 6..7]
        );
        assert_eq!(partition(&frames, Some(&[a; 7])), [0..5, 5..6, 6..7]);
        assert_eq!(
            partition(&frames, None),
            [0..2, 2..3, 3..4, 4..5, 5..6, 6..7]
        );
    }

    #[test]
    fn missing_key_packet_evidence_falls_back() {
        let packet = br#"{"packets":[{"pts":0,"pos":"48","flags":"K__"}]}"#;
        assert_eq!(anchors(packet, 1), Some(vec![(48, 0)]));
        assert_eq!(anchors(packet, 2), None);
        assert_eq!(
            anchors(br#"{"packets":[{"pts":0,"pos":"48","flags":"___"}]}"#, 1),
            None
        );
        assert_eq!(
            anchors(br#"{"packets":[{"pts":0,"pos":"N/A","flags":"K__"}]}"#, 1),
            None
        );
    }
}
