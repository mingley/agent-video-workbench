//! Import source-time subtitle sidecars as versioned plain-text transcripts.
use crate::{
    Error, Result,
    store::Store,
    workflow::{self, Cue, Transcript},
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use subtp::{
    srt::{SrtTimestamp, SubRip},
    vtt::{VttBlock, VttTimestamp, WebVtt},
};

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportDetails {
    generated_cue_ids: usize,
    notes: usize,
    styles: usize,
    regions: usize,
    positioned_cues: usize,
    cues_with_markup: usize,
    voice_labels: usize,
    inline_timestamps: usize,
}

struct Sidecar {
    format: &'static str,
    cues: Vec<Cue>,
    details: ImportDetails,
}

fn milliseconds(h: u8, m: u8, s: u8, ms: u16) -> Result<i64> {
    if m > 59 || s > 59 {
        return Err(invalid("subtitle minutes and seconds must be in 00..59"));
    }
    Ok(((i64::from(h) * 60 + i64::from(m)) * 60 + i64::from(s)) * 1000 + i64::from(ms))
}

fn srt_time(t: SrtTimestamp) -> Result<i64> {
    milliseconds(t.hours, t.minutes, t.seconds, t.milliseconds)
}

fn vtt_time(t: VttTimestamp) -> Result<i64> {
    milliseconds(t.hours, t.minutes, t.seconds, t.milliseconds)
}

fn timestamp_token(tag: &str, decimal: char) -> bool {
    let Some((time, fraction)) = tag.rsplit_once(decimal) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unit = |s: &str| s.len() == 2 && digits(s) && s.as_bytes()[0] <= b'5';
    let mut parts = time.rsplit(':');
    fraction.len() == 3
        && digits(fraction)
        && parts.next().is_some_and(unit)
        && parts.next().is_some_and(unit)
        && parts.next().is_none_or(|h| h.len() >= 2 && digits(h))
        && parts.next().is_none()
}

/// Interpret supported cue markup before decoding entities, so escaped literal tags stay text.
fn plain_text(input: &str, webvtt: bool, details: &mut ImportDetails) -> Result<String> {
    let mut text = String::with_capacity(input.len());
    let mut rest = input;
    let mut formatted = false;
    while let Some((literal, after)) = rest.split_once('<') {
        text.push_str(&html_escape::decode_html_entities(literal));
        rest = after;
        let Some(end) = after
            .find(['<', '>'])
            .filter(|&i| after.as_bytes()[i] == b'>')
        else {
            text.push('<');
            continue;
        };
        let tag = after[..end].trim();
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(['.', ' ', '\t', '/'])
            .next()
            .unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "v" if webvtt => {
                if !closing && let Some((_, voice)) = tag.split_once(char::is_whitespace) {
                    let voice = voice.trim();
                    if !voice.is_empty() {
                        if text.chars().next_back().is_some_and(|c| !c.is_whitespace()) {
                            text.push(' ');
                        }
                        text.push_str(&html_escape::decode_html_entities(voice));
                        text.push_str(": ");
                        details.voice_labels += 1;
                    }
                }
            }
            "rt" | "ruby" if webvtt => {
                return Err(invalid(
                    "WebVTT ruby annotations need a reviewed plain-text transcript",
                ));
            }
            "b" | "i" | "u" => {}
            "c" | "lang" if webvtt => {}
            "font" if !webvtt => {}
            "br" if !webvtt && !closing => text.push('\n'),
            _ if webvtt && timestamp_token(tag, '.') => details.inline_timestamps += 1,
            _ => {
                text.push('<');
                text.push_str(&html_escape::decode_html_entities(&after[..=end]));
                rest = &after[end + 1..];
                continue;
            }
        }
        formatted = true;
        rest = &after[end + 1..];
    }
    text.push_str(&html_escape::decode_html_entities(rest));
    details.cues_with_markup += usize::from(formatted);
    Ok(text)
}

impl Sidecar {
    fn cue(&mut self, id: String, start_ms: i64, end_ms: i64, lines: &[String]) -> Result<()> {
        if self.cues.len() == workflow::MAX_TRANSCRIPT_CUES {
            return Err(invalid("subtitle document exceeds 20000 cues"));
        }
        // A missing blank separator can otherwise turn the next cue's timing into spoken words.
        let decimal = if self.format == "webvtt" { '.' } else { ',' };
        if lines.iter().any(|line| {
            line.split_once("-->").is_some_and(|(left, right)| {
                timestamp_token(left.trim(), decimal)
                    && right
                        .split_whitespace()
                        .next()
                        .is_some_and(|end| timestamp_token(end, decimal))
            })
        }) {
            return Err(invalid(
                "unexpected subtitle timing in cue text; separate cues with a blank line",
            ));
        }
        let text = plain_text(
            &lines.join("\n"),
            self.format == "webvtt",
            &mut self.details,
        )?;
        self.cues.push(Cue {
            id,
            start_ms,
            end_ms,
            text,
        });
        Ok(())
    }

    fn assign_ids(&mut self) {
        // Reserve every explicit ID first, including IDs appearing after an anonymous cue.
        let reserved: BTreeSet<_> = self
            .cues
            .iter()
            .filter(|cue| workflow::id(&cue.id).is_ok())
            .map(|cue| cue.id.clone())
            .collect();
        let mut used = BTreeSet::new();
        let mut next = 1;
        for cue in &mut self.cues {
            if reserved.contains(&cue.id) && used.insert(cue.id.clone()) {
                continue;
            }
            loop {
                let generated = format!("cue_{next}");
                next += 1;
                if !reserved.contains(&generated) {
                    cue.id = generated;
                    self.details.generated_cue_ids += 1;
                    break;
                }
            }
        }
    }
}

fn parse(document: &str) -> Result<Sidecar> {
    if document.len() > crate::json::MAX_BYTES || document.contains('\0') {
        return Err(invalid(
            "subtitle document must be UTF-8 text of at most 8 MiB with no NUL",
        ));
    }
    let lf = document
        .strip_prefix('\u{feff}')
        .unwrap_or(document)
        .replace("\r\n", "\n");
    let mut input = String::with_capacity(lf.len() + 1);
    for line in lf.split(['\r', '\n']) {
        if !line.trim_matches([' ', '\t']).is_empty() {
            input.push_str(line);
        }
        input.push('\n');
    }
    let webvtt = input.starts_with("WEBVTT");
    let mut sidecar = Sidecar {
        format: if webvtt { "webvtt" } else { "srt" },
        cues: Vec::new(),
        details: ImportDetails::default(),
    };
    if webvtt {
        let header = input.split("\n\n").next().unwrap_or_default();
        let signature = header.lines().next().unwrap_or_default();
        if !(signature == "WEBVTT"
            || signature.starts_with("WEBVTT ")
            || signature.starts_with("WEBVTT\t"))
            || header.contains("-->")
        {
            return Err(invalid(
                "invalid WebVTT header; separate the header and cues with a blank line",
            ));
        }
        if header
            .lines()
            .any(|line| line.trim_start().starts_with("X-TIMESTAMP-MAP"))
        {
            return Err(invalid(
                "WebVTT X-TIMESTAMP-MAP needs an external media clock; import captions in source-relative time",
            ));
        }
        let vtt = WebVtt::parse(&input).map_err(|e| invalid(format!("invalid WebVTT: {e}")))?;
        for block in vtt.blocks {
            match block {
                VttBlock::Que(cue) => {
                    sidecar.details.positioned_cues += usize::from(cue.settings.is_some());
                    sidecar.cue(
                        cue.identifier.unwrap_or_default(),
                        vtt_time(cue.timings.start)?,
                        vtt_time(cue.timings.end)?,
                        &cue.payload,
                    )?;
                }
                VttBlock::Comment(_) => sidecar.details.notes += 1,
                VttBlock::Style(_) => sidecar.details.styles += 1,
                VttBlock::Region(_) => sidecar.details.regions += 1,
            }
        }
    } else {
        let srt = SubRip::parse(&input).map_err(|e| invalid(format!("invalid SubRip: {e}")))?;
        for cue in srt.subtitles {
            sidecar.details.positioned_cues += usize::from(cue.line_position.is_some());
            sidecar.cue(
                cue.sequence.to_string(),
                srt_time(cue.start)?,
                srt_time(cue.end)?,
                &cue.text,
            )?;
        }
    }
    if sidecar.cues.is_empty() {
        return Err(invalid("subtitle document contains no cues"));
    }
    sidecar.assign_ids();
    Ok(sidecar)
}

pub(crate) fn import(
    store: &mut Store,
    asset_id: String,
    language: String,
    document: &str,
    expected: u64,
    key: &str,
    dry_run: bool,
) -> Result<Value> {
    if key.trim().is_empty() || !(8..=200).contains(&key.len()) {
        return Err(invalid("idempotency key requires 8..200 nonblank bytes"));
    }
    if language.trim().is_empty() || language.len() > 64 || language.chars().any(char::is_control) {
        return Err(invalid(
            "subtitle language requires 1..64 bytes, such as en or en-US",
        ));
    }
    let sidecar = parse(document)?;
    let count = sidecar.cues.len();
    let document_sha = format!("{:x}", Sha256::digest(document.as_bytes()));
    let request = json!({"kind":"subtitle.import","assetId":asset_id,"language":language,"documentSha256":document_sha,"expectedRevision":expected});
    let transcript = Transcript {
        asset_id,
        language,
        provider: sidecar.format.into(),
        cues: sidecar.cues,
    };
    let (outcome, version) = store.save_transcript(transcript, expected, key, request, dry_run)?;
    let mut result = serde_json::to_value(outcome)?;
    result["format"] = json!(sidecar.format);
    result["cueCount"] = json!(count);
    result["documentSha256"] = json!(document_sha);
    result["transcriptSha256"] = json!(version);
    result["conversion"] = serde_json::to_value(sidecar.details)?;
    result["dryRun"] = json!(dry_run);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vtt_markup_metadata_and_reserved_identifiers() {
        let data = "\u{feff}WEBVTT Tutorial\r\n \t\r\nNOTE example\r\n\r\nSTYLE\r\n::cue { color: lime; }\r\n\r\nREGION\r\nid:caption\r\n\r\n00:00.020 --> 00:01.001 line:1\r\n<v Jo &amp; Li><c.ui>Try</c> &lt;b&gt;<00:00.050> this\r\n\r\ncue_1\r\n00:01.001 --> 00:02.001\r\n<i>Next</i> &#x1f3ac;\r\n\r\nname with spaces\r\n00:02.001 --> 00:03.777\r\nTwo\r\nlines";
        let s = parse(data).unwrap();
        assert_eq!(s.format, "webvtt");
        assert_eq!(
            s.cues.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["cue_2", "cue_1", "cue_3"]
        );
        assert_eq!((s.cues[0].start_ms, s.cues[0].end_ms), (20, 1001));
        assert_eq!(s.cues[0].text, "Jo & Li: Try <b> this");
        assert_eq!(s.cues[1].text, "Next 🎬");
        assert_eq!(s.cues[2].text, "Two\nlines");
        assert_eq!(
            (
                s.details.notes,
                s.details.styles,
                s.details.regions,
                s.details.positioned_cues
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (
                s.details.generated_cue_ids,
                s.details.voice_labels,
                s.details.inline_timestamps,
                s.details.cues_with_markup
            ),
            (2, 1, 1, 2)
        );
    }

    #[test]
    fn adjacent_voice_labels_keep_a_word_boundary() {
        let doc = "WEBVTT\n\n00:00.000 --> 00:01.000\n<v Sam>Wait!</v><v Tess>Ready.</v>";
        let parsed = parse(doc).unwrap();
        assert_eq!(parsed.cues[0].text, "Sam: Wait! Tess: Ready.");
        assert_eq!(parsed.details.voice_labels, 2);
    }

    #[test]
    fn subrip_preserves_literals_renumbers_duplicates_and_accepts_overlaps() {
        let data = "9\r00:00:00,140 --> 00:00:01,200\r3 choices: A --> B, <draft> &amp; &lt;i&gt;\r\r9\r00:00:00,999 --> 00:00:02,500\r<i>Oui</i><br/>Café";
        let s = parse(data).unwrap();
        assert_eq!(s.cues[0].id, "9");
        assert_eq!(s.cues[1].id, "cue_1");
        assert_eq!(s.cues[0].text, "3 choices: A --> B, <draft> & <i>");
        assert_eq!(s.cues[1].text, "Oui\nCafé");
        assert_eq!((s.cues[1].start_ms, s.cues[1].end_ms), (999, 2500));
    }

    #[test]
    fn rejects_unmapped_clocks_invalid_timestamps_and_incomplete_cues() {
        for doc in [
            "WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:9000\n\n00:00.000 --> 00:01.000\nx",
            "WEBVTT\n00:00.000 --> 00:01.000\nhidden cue\n\n00:01.000 --> 00:02.000\nx",
            "WEBVTT\n\nNOTE no actual cues",
            "WEBVTT\n\n00:00.000 --> 00:01.000\n<ruby>a<rt>b</rt></ruby>",
            "1\n00:70:00,000 --> 02:00:00,000\nx",
            "1\n00:00:00,000 --> 00:00:60,000\nx",
            "1\n00:00:00,000 --> 00:00:01,010\nx\n2\n00:00:02,000 --> 00:00:03,000\ny",
            "1\n00:00:00,000 --> 00:00:01,010\nok\n\n2\nbad timing\nlost cue",
            "1\n00:00:00,000 --> 00:00:01,010\nbad\0text",
        ] {
            assert!(parse(doc).is_err(), "{doc}");
        }
    }
}
