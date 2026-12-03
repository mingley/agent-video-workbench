//! OpenTimelineIO cut/track subset with explicit losses and exact native times.
use crate::{
    Error, Result,
    store::{Outcome, Store},
    studio, workflow,
};
use agentcut_core::{
    AssetKind, ClipData, ItemPayload, Project, RationalRate, RationalTime, Sequence, TimeRange,
    TimelineItem, Track, TrackType,
};
use serde_json::{Value, json};

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}
fn otio_time(t: RationalTime) -> Value {
    json!({"OTIO_SCHEMA":"RationalTime.1","value":t.value,"rate":t.rate.as_f64()})
}
fn range(start: RationalTime, duration: RationalTime, rate: RationalRate) -> Value {
    // Many NLEs infer a sequence rate from its clips. Use frames whenever
    // doing so is lossless, keeping subframe source positions in their own clock.
    let start = start.rescale_exact(rate).unwrap_or(start);
    let duration = duration.rescale_exact(rate).unwrap_or(duration);
    json!({"OTIO_SCHEMA":"TimeRange.1","start_time":otio_time(start),"duration":otio_time(duration)})
}
fn append_cut(
    children: &mut Vec<Value>,
    cursor: &mut RationalTime,
    item: &TimelineItem,
    clip: Value,
    rate: RationalRate,
) -> Result<()> {
    match item.start.checked_cmp(*cursor)? {
        std::cmp::Ordering::Less=>return Err(invalid("OTIO subset requires non-overlapping items within each track")),
        std::cmp::Ordering::Greater=>children.push(json!({"OTIO_SCHEMA":"Gap.1","name":"Timeline gap","source_range":range(RationalTime::zero(rate),item.start.checked_sub(*cursor)?,rate),"metadata":{}})),
        std::cmp::Ordering::Equal=>{}
    }
    children.push(clip);
    *cursor = item.end_exclusive()?;
    Ok(())
}

fn otio_track(track: &Track, name: &str, kind: &str, children: Vec<Value>, enabled: bool) -> Value {
    json!({"OTIO_SCHEMA":"Track.1","enabled":enabled,"name":name,"kind":kind,"children":children,
        "source_range":null,"effects":[],"markers":[],"metadata":{"avwEnabled":track.enabled,"avwMuted":track.muted,"avwSolo":track.solo}})
}

pub fn export(project: &Project, sequence: &str) -> Result<Value> {
    let seq = project.require_sequence(sequence)?;
    let mut tracks = Vec::new();
    let mut losses = Vec::new();
    for track in &seq.tracks {
        if !matches!(track.track_type, TrackType::Video | TrackType::Audio) {
            for item in &track.items {
                losses.push(json!({"entityId":item.id,"feature":"caption/text/graphics","policy":"omitted; timing gaps preserved in other tracks"}));
            }
            continue;
        }
        let mut items: Vec<_> = track.items.iter().filter(|i| i.enabled).collect();
        items.sort_by(|a, b| {
            a.start
                .checked_cmp(b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut cursor = RationalTime::zero(seq.frame_rate);
        let mut children = Vec::new();
        let mut sound = Vec::new();
        let mut audio_cursor = cursor;
        for item in items {
            let Some(clip) = item.payload.as_clip() else {
                losses.push(
                    json!({"entityId":item.id,"feature":"non-clip payload","policy":"omitted"}),
                );
                continue;
            };
            if !clip.video.speed.is_normal() {
                return Err(invalid(
                    "OTIO subset requires normal-speed clips; speed/freeze cannot be silently flattened",
                ));
            }
            let asset = project.require_asset(&clip.asset_id)?;
            if !matches!(asset.kind, AssetKind::Video | AssetKind::Audio) {
                return Err(invalid("OTIO cut subset requires video/audio media"));
            }
            if !item.effects.is_empty()
                || !item.keyframes.is_empty()
                || !clip.video.crop.is_none()
                || clip.transform != agentcut_core::Transform2d::identity()
                || clip.audio.gain_db != 0.0
            {
                losses.push(json!({"entityId":item.id,"feature":"effects, animation, crop, transform and audio finishing","policy":"omitted; originals and timing preserved"}));
            }
            let has_embedded_audio = track.track_type == TrackType::Video
                && clip.audio.enabled
                && asset.metadata.audio.is_some();
            let mut entry = json!({
                "OTIO_SCHEMA":"Clip.1","name":item.name,
                "source_range":range(clip.source_range.start,clip.source_range.duration,seq.frame_rate),
                "media_reference":{"OTIO_SCHEMA":"ExternalReference.1","target_url":asset.uri,
                    "available_range":asset.metadata.duration.map(|d|range(RationalTime::zero(d.rate),d,seq.frame_rate)),
                    "metadata":{"avwSha256":asset.fingerprint.sha256}},
                "effects":[],"markers":[],
                "metadata":{"avwExactSourceRange":clip.source_range,"avwExactTimelineDuration":item.duration,
                    "avwAudioEnabled":clip.audio.enabled,"avwItemId":item.id}
            });
            if has_embedded_audio {
                append_cut(
                    &mut sound,
                    &mut audio_cursor,
                    item,
                    entry.clone(),
                    seq.frame_rate,
                )?;
                entry["metadata"]["avwAudioEnabled"] = json!(false);
            }
            append_cut(&mut children, &mut cursor, item, entry, seq.frame_rate)?;
        }
        let audio = track.track_type == TrackType::Audio;
        tracks.push(otio_track(
            track,
            &track.name,
            if audio { "Audio" } else { "Video" },
            children,
            track.enabled && (!audio || !track.muted),
        ));
        if !sound.is_empty() {
            tracks.push(otio_track(
                track,
                &format!("{} audio", track.name),
                "Audio",
                sound,
                track.enabled && !track.muted,
            ));
        }
    }
    if !seq.transitions.is_empty() || !seq.buses.is_empty() {
        losses.push(
            json!({"entityId":sequence,"feature":"transitions/audio buses","policy":"omitted"}),
        );
    }
    Ok(
        json!({"document":{"OTIO_SCHEMA":"Timeline.1","name":seq.name,"global_start_time":otio_time(RationalTime::zero(seq.frame_rate)),"tracks":{"OTIO_SCHEMA":"Stack.1","name":"Tracks","children":tracks,"effects":[],"markers":[],"source_range":null,"metadata":{}},"metadata":{"avwInterchangeVersion":2,"avwCanvas":seq.canvas,"avwFrameRate":seq.frame_rate,"avwMarkers":seq.markers,"avwSourceRevision":project.revision,"avwLossReport":losses}},"lossReport":losses,"supportedSubset":"OpenTimelineIO Timeline.1/Track.1/Clip.1/Gap.1; normal-speed cuts, tracks, exact source bindings and marker metadata"}),
    )
}
fn read_time(value: &Value) -> Result<RationalTime> {
    // The reference OTIO writer serializes whole ticks as JSON doubles.
    let ticks = value["value"]
        .as_i64()
        .or_else(|| {
            let n = value["value"].as_f64()?;
            (n.fract() == 0.0 && n.abs() < (1_u64 << 53) as f64).then_some(n as i64)
        })
        .ok_or_else(|| invalid("OTIO time value must be an exact integer"))?;
    let rate = value["rate"]
        .as_f64()
        .filter(|r| (0.0..=1_000_000.0).contains(r) && *r > 0.0)
        .ok_or_else(|| invalid("OTIO time rate invalid"))?;
    // Recover common fractional frame rates exactly, including 30000/1001.
    for denominator in [1_u32, 1001, 10, 100, 1000, 10_000, 100_000, 1_000_000] {
        let numerator = (rate * f64::from(denominator)).round();
        if numerator >= 1.0
            && numerator <= f64::from(u32::MAX)
            && numerator / f64::from(denominator) == rate
        {
            return Ok(RationalTime::new(
                ticks,
                RationalRate::new(numerator as u32, denominator)?,
            ));
        }
    }
    Err(invalid("OTIO time rate cannot be represented exactly"))
}

fn source_times(item: &Value) -> Result<(TimeRange, RationalTime)> {
    let range = &item["source_range"];
    let exact: Option<TimeRange> = item["metadata"]
        .get("avwExactSourceRange")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?;
    // Preserve the original rational clocks only when the standard fields still
    // describe them. An outside editor can retain metadata when it trims a cut.
    let read = |v: &Value, old: Option<RationalTime>| -> Result<RationalTime> {
        if let Some(old) = old
            && v["rate"].as_f64() == Some(old.rate.as_f64())
            && (v["value"].as_i64() == Some(old.value)
                || (!v["value"].is_i64()
                    && old.value.unsigned_abs() < 1_u64 << 53
                    && v["value"].as_f64() == Some(old.value as f64)))
        {
            return Ok(old);
        }
        let standard = read_time(v)?;
        if let Some(old) = old
            && old.same_instant(standard)?
        {
            return Ok(old);
        }
        Ok(standard)
    };
    let start = read(&range["start_time"], exact.map(|r| r.start))?;
    let duration = read(&range["duration"], exact.map(|r| r.duration))?;
    let source = TimeRange::new(start, duration)?;
    let timeline_duration = match (exact, item["metadata"].get("avwExactTimelineDuration")) {
        (Some(old), Some(value)) if old.duration.same_instant(duration)? => {
            serde_json::from_value(value.clone())?
        }
        _ => duration,
    };
    Ok((source, timeline_duration))
}

fn media_reference(item: &Value) -> Result<&Value> {
    let reference = match item["OTIO_SCHEMA"].as_str() {
        Some("Clip.1") => &item["media_reference"],
        Some("Clip.2") => {
            let key = item["active_media_reference_key"]
                .as_str()
                .ok_or_else(|| invalid("OTIO active media reference key missing"))?;
            item["media_references"]
                .get(key)
                .ok_or_else(|| invalid("OTIO active media reference missing"))?
        }
        _ => return Err(invalid("unsupported OTIO item; no silent import loss")),
    };
    if reference["OTIO_SCHEMA"] != "ExternalReference.1" {
        return Err(invalid("OTIO cut requires an external media reference"));
    }
    Ok(reference)
}

fn media_hash(reference: &Value) -> Result<&str> {
    // Editors may drop AVW metadata but retain the content-addressed path.
    // Resolve only against already imported assets. Never open a document URL.
    let url = reference["target_url"].as_str().unwrap_or("");
    let path = std::path::Path::new(url);
    let named_hash = path
        .parent()
        .filter(|p| p.ends_with("originals"))
        .and_then(|_| path.file_name()?.to_str())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()));
    match (reference["metadata"]["avwSha256"].as_str(), named_hash) {
        (Some(sha), Some(name)) if sha != name => {
            Err(invalid("OTIO media reference has conflicting hashes"))
        }
        (Some(sha), _) | (None, Some(sha)) => Ok(sha),
        _ => Err(invalid(
            "OTIO media requires a known source hash for exact local relinking",
        )),
    }
}

fn import_track(
    track: &Value,
    id: &str,
    n: usize,
    rate: RationalRate,
    project: &Project,
) -> Result<Track> {
    if track["OTIO_SCHEMA"] != "Track.1" {
        return Err(invalid("unsupported OTIO stack child"));
    }
    let kind = match track["kind"].as_str() {
        Some("Video") => TrackType::Video,
        Some("Audio") => TrackType::Audio,
        _ => return Err(invalid("unsupported OTIO track kind")),
    };
    let mut out = Track::empty(
        format!("{id}_track{n}"),
        track["name"].as_str().unwrap_or("Track"),
        kind,
        n as u32,
    );
    out.enabled = track["enabled"].as_bool().unwrap_or(true)
        && track["metadata"]["avwEnabled"].as_bool().unwrap_or(true);
    out.muted = track["metadata"]["avwMuted"].as_bool().unwrap_or(false);
    out.solo = track["metadata"]["avwSolo"].as_bool().unwrap_or(false);
    let mut at = RationalTime::zero(rate);
    let items = track["children"]
        .as_array()
        .ok_or_else(|| invalid("OTIO track children missing"))?;
    if items.len() > 5000 {
        return Err(invalid("OTIO exceeds 5000 items per track"));
    }
    for (i, item) in items.iter().enumerate() {
        if item["OTIO_SCHEMA"] == "Gap.1" {
            at = at.checked_add(read_time(&item["source_range"]["duration"])?)?;
            continue;
        }
        let sha = media_hash(media_reference(item)?)?;
        if item["effects"].as_array().is_some_and(|e| !e.is_empty())
            || item["markers"].as_array().is_some_and(|e| !e.is_empty())
        {
            return Err(invalid(
                "OTIO clip effects/markers are outside the import subset",
            ));
        }
        let asset = project
            .assets
            .iter()
            .find(|a| a.fingerprint.sha256.as_deref() == Some(sha))
            .ok_or_else(|| {
                invalid("OTIO media is missing; import/relink its original hash first")
            })?;
        let (source, duration) = source_times(item)?;
        let mut clip = ClipData::new(&asset.id, source);
        // Standard video tracks carry picture. Legacy AVW video tracks may
        // explicitly carry their embedded audio; modern exports split it out.
        clip.audio.enabled = item["metadata"]["avwAudioEnabled"]
            .as_bool()
            .unwrap_or(kind == TrackType::Audio);
        out.items.push(TimelineItem {
            id: format!("{id}_clip{n}_{i}"),
            name: item["name"].as_str().unwrap_or("Clip").into(),
            enabled: item["enabled"].as_bool().unwrap_or(true),
            start: at,
            duration,
            linked_group_id: None,
            payload: ItemPayload::Clip(clip),
            effects: Vec::new(),
            keyframes: Vec::new(),
            extensions: Default::default(),
        });
        at = at.checked_add(duration)?;
    }
    Ok(out)
}

fn import_sequence(
    project: &Project,
    document: &Value,
    id: &str,
    format_from_sequence: Option<&str>,
) -> Result<Sequence> {
    let format = project.require_sequence(format_from_sequence.unwrap_or("seq_main"))?;
    if document["OTIO_SCHEMA"] != "Timeline.1" || document["tracks"]["OTIO_SCHEMA"] != "Stack.1" {
        return Err(invalid("expected supported OTIO Timeline.1 and Stack.1"));
    }
    let metadata = &document["metadata"];
    let rate = if let Some(value) = metadata.get("avwFrameRate") {
        serde_json::from_value(value.clone())?
    } else if document["global_start_time"].is_null() {
        format.frame_rate
    } else {
        read_time(&document["global_start_time"])?.rate
    };
    let canvas = if let Some(value) = metadata.get("avwCanvas") {
        serde_json::from_value::<agentcut_core::Canvas>(value.clone())?
    } else {
        format.canvas
    };
    if canvas.width > 4096 || canvas.height > 4096 {
        return Err(invalid("OTIO canvas exceeds worker limit"));
    }
    let mut seq = Sequence::new(
        id,
        document["name"].as_str().unwrap_or(id),
        canvas.width,
        canvas.height,
        rate,
        48_000,
    );
    seq.canvas = canvas;
    if let Some(markers) = metadata.get("avwMarkers") {
        seq.markers = serde_json::from_value(markers.clone())?;
        for marker in &mut seq.markers {
            marker.id = format!("{id}_{}", marker.id);
        }
    }
    let tracks = document["tracks"]["children"]
        .as_array()
        .ok_or_else(|| invalid("OTIO tracks missing"))?;
    if tracks.len() > 100 {
        return Err(invalid("OTIO exceeds 100 tracks"));
    }
    seq.tracks = tracks
        .iter()
        .enumerate()
        .map(|(n, track)| import_track(track, id, n, rate, project))
        .collect::<Result<_>>()?;
    seq.extensions.insert(
        "avw.interchange".into(),
        json!({"format":"OpenTimelineIO cut subset","lossReport":metadata["avwLossReport"]}),
    );
    Ok(seq)
}

impl Store {
    pub fn interchange_import(
        &mut self,
        document: &Value,
        id: &str,
        expected: u64,
        key: &str,
        dry_run: bool,
    ) -> Result<Outcome> {
        self.import_otio(document, id, expected, key, dry_run, None)
    }

    pub fn import_otio(
        &mut self,
        document: &Value,
        id: &str,
        expected: u64,
        key: &str,
        dry_run: bool,
        format_from_sequence: Option<&str>,
    ) -> Result<Outcome> {
        workflow::id(id)?;
        let mut payload = json!({"kind":"interchange.import","document":document,"sequenceId":id,"expectedRevision":expected});
        if let Some(format) = format_from_sequence {
            payload["formatFromSequence"] = json!(format);
        }
        self.change(key, expected, payload, dry_run, |project| {
            let seq = import_sequence(project, document, id, format_from_sequence)?;
            let mut next = project.clone();
            next.sequences.push(seq);
            studio::validate(&next)?;
            Ok(next)
        })
    }
}
