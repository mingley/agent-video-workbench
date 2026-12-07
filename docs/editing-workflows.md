# Review and hand off an edit

These commands are available on the 0.6.0 source branch. Use `avw --version`
to check your installed binary. Each operation also accepts a JSON request
through `avw request -` or the MCP `avw` tool. The examples use an existing
project named `project` and a sequence named `cut`.

## Preview the section being revised

```sh
revision=$(avw --result-pointer /revision status project)
avw preview-range project cut revised-section.mp4 \
  --expected-revision "$revision" --start-frame 330 --end-frame 480
```

At 30 fps this writes seconds 11 through 16 to a new MP4. The start frame is
inclusive and the end frame exclusive. Choose a range of up to 30 seconds
within the output. The response identifies the revision, frame rate, frame
count, color profile, SHA-256 and path. The preview starts at zero. Add
`startFrame` to a preview frame index to locate it on the edit.

Preview uses the master compositor and mix with the authored captions, cuts,
animation and overlays. The file is fully decoded and checked before the
destination becomes visible. Previews use the same per-project worker lock.
The response reports `globalLoudnessFinishPending` for projects with a
whole-program loudness target. Use the completed master for the final level.
Independent encodes may differ slightly at pixel and sample level. For
source-preserving cuts, AVW can skip clips outside the window when their
boundaries fall on audio samples. Composed effects and long individual shots
can require decoding earlier footage.

## Find text shown in a recording

Install Tesseract 5 and the trained data for the requested language on the
worker. English uses `eng` by default. This dependency is optional for ordinary edits.

```sh
id=$(avw --result-pointer /id screen-text project screen_recording \
  --start-ms 0 --end-ms 60000 --sample-every-ms 1000 \
  --expected-revision "$revision" --key screen-first-minute)
avw job-status project "$id" --wait-ms 20000
avw screen-search project 'permission denied'
```

Wait for the index to succeed before searching it. The worker samples at
observed source timestamps and caches the index with the source, sampling
parameters, backend, OCR version and language model identity. Request up to
64 samples within five minutes per job. Choose finer spacing for short-lived
messages. Search matches text literally after case and whitespace normalization.
Consecutive matching samples share one result with first and last observed times.
A match identifies the source, recognized text, time, and a playable source
context request. Check the video before using the wording. The response lists
the windows searched and any missed samples.

By default search considers the 32 most recent successful OCR jobs. Use
`--job-ids ID1,ID2` to choose specific jobs. Earlier indexes can serve later
project revisions while the source identity still matches.

## Import captions from an SRT or WebVTT file

Use captions timed to the imported source recording. If the file came from an
edited export, import that video as the source so the captions use its clock.

```sh
avw subtitle-import project interview_a interview.en.srt \
  --language en --expected-revision "$revision" --key interview-captions --dry-run
revision=$(avw --result-pointer /revision subtitle-import project interview_a interview.en.srt \
  --language en --expected-revision "$revision" --key interview-captions)
avw transcript-search project "reference dialogue" --asset-id interview_a --across-cues
```

The CLI also accepts `-` for standard input. For JSON or MCP, send
`command: "subtitle-import"` with `project`, `assetId`, `language`,
`expectedRevision`, `key`, and the UTF-8 file contents in `document`.
Set `dryRun` to check the proposed revision before committing. Retry the
same request with the same key to replay its outcome. The result includes cue count,
document and transcript SHA-256 hashes, and a `conversion` summary.

Numbered SubRip cues keep their decimal numbers as IDs. WebVTT cues keep
identifiers compatible with AVW. Missing, repeated or incompatible IDs receive
`cue_1`, `cue_2`, and so on, skipping reserved IDs. Millisecond intervals,
overlaps, line breaks and Unicode text are retained. Voice tags become speaker
labels. Presentation settings and inline word timestamps are counted in the
conversion summary. Segmented WebVTT with an external timestamp map and ruby
annotations require conversion to reviewed, source-relative plain text first.
[WebVTT format](https://www.w3.org/TR/webvtt1/) · [SubRip format](https://www.loc.gov/preservation/digital/formats/fdd/fdd000569.shtml)

The import uses the existing transcript history. If the active transcript has
reviewed corrections, the new version is archived. Use the returned
`transcriptSha256` as `analysisVersion` in the studio `transcript-select`
action when you want to switch versions.

## Audition and order interview quotes

Choose cue IDs from the active transcript. Save a selection such as this as
`quotes.json` and edit its order or `selected` fields as you listen.

```json
{
  "outputId": "interview_draft",
  "name": "Interview draft",
  "brief": {"objective": "Open with the decision, then explain the reason"},
  "quotes": [
    {"id":"opening","assetId":"interview_a","firstCueId":"answer_3","lastCueId":"answer_4","selected":true,"reason":"States the decision"},
    {"id":"alternate","assetId":"interview_b","firstCueId":"answer_1","selected":false,"reason":"Alternate opening"}
  ]
}
```

```sh
avw quote-selects project --expected-revision "$revision" --request quotes.json
avw --result-pointer /planRequest quote-selects project \
  --expected-revision "$revision" --request quotes.json | avw request -
```

Every quote has a source-bound audition request with surrounding context.
Passages follow source time, including when the original transcript listed its cues out of order.
The second command plans the selected passages in caller order. For an
audition-only collection, clear every selection and use the individual
`previewRequest` fields. The planner retains its existing speech-handle,
tight-cut, and reordering checks. Use the optional `frameRate` and `color` fields
for takes requiring explicit frame-rate or color conversion. [Review and apply an edit plan](edit-planning.md)

## Check a completed render for unexpected holds or silence

```sh
avw content-qc project "$render_job" --min-duration-ms 1000
```

Use the ID of a completed `render-start` job. The scan decodes its verified
master and returns black, frozen and silent intervals in output milliseconds.
Each finding includes a ready-to-send `reviewRequest` for frames or audio.
The duration threshold is 100–60000 ms. Silence is measured across the mix at
−50 dB and the freeze detector uses −60 dB. The scan includes open intervals
at the end of the file. It reports the total count and returns up to 200
findings. Review intentional slides, fades and quiet passages in context.

## Hand editable cuts to another editor

```sh
avw --result-pointer /document interchange-export project cut > project/cut.otio
avw interchange-import project returned_cut --document project/returned.otio \
  --format-from-sequence cut --expected-revision "$revision" --key returned-cut-01
```

Keep the OTIO file alongside the project's `originals/` directory so the
editor can resolve the relative media paths. For another workspace, use
`backup` and `backup-restore` to transfer the managed media and project first.
Inspect the export's `lossReport` when handing off captions, effects, or
transitions. Include a reference render when those decisions matter.

AVW exports normal-speed cuts with explicit picture and sound tracks.
Trim both sides of a linked audio/video edit in the external editor.
On import, standard clip ranges govern external trims. AVW retains exact
native timing when it still agrees. Both legacy clip references and current
OTIO active media references are supported. Media must match an already imported
original by content hash. An editor that removes AVW metadata can preserve
that binding through `originals/<sha256>`. Use `--format-from-sequence`
when a save drops the AVW canvas or frame rate. External edits become a new
sequence with their own revision history.
