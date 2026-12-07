# Develop Agent Video Workbench 0.6.0

The Rust application provides durable local projects, a typed CLI/JSON API,
MCP stdio, source inspection, optional local transcription, captioned named
outputs and persistent rendering workers. Read [the agent guide](AGENT_GUIDE.md)
for the editing workflow and [deployment](docs/deployment.md) for installation,
MCP configuration and restart behavior. The qualified scope is in
[implementation status](docs/implementation-status.md).

## Prerequisites and required checks

Use latest stable Rust (`rustup update stable`); the manifest currently requires
Rust 1.99+. The stable toolchain file includes rustfmt and Clippy. A C compiler
builds bundled SQLite. The qualified runtime is FFmpeg/ffprobe 8.0.1 with libx264, AAC and
caption filters (`doctor` tests capabilities rather than enforcing version 8); source-preserving 10-bit/HDR output also needs libx265. Captions
need an imported, licensed TTF font. Linux x86_64/ARM64 on persistent
local block storage is the qualified route. No GUI, GPU, Node or model service
is needed to run the binary.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
python3 scripts/check-schema.py target/release/avw
```

Format changes with `cargo fmt --all`. Never suppress warnings to pass Clippy.
The generated request contract is
[service-request.schema.json](specs/schemas/service-request.schema.json).
Regenerate it from the `result` in `avw schema` when request types change.
`describe OPERATION` provides examples and the domain property registry;
`apply --dry-run` checks actual parameters, time arithmetic and project policy.
The older draft schemas remain design documents. `AGENT_GUIDE.md` is embedded
at build time; published archives retain their release-source guide, while
repository documentation can refine examples between binary releases.

During iterative development, prefer these local checks and the affected media
or browser evaluations. A commit message containing `[skip ci]` avoids launching
the two native GitHub Actions jobs for that push. Omit the marker when native CI
is needed for a specific qualification or release, and record its actual result;
local checks do not establish ARM64 or release qualification.

Internal PRs reuse their source branch's push qualification; fork PRs still run
native qualification in this repository. Verify a successful push run on the
exact internal PR head before merging. A release-request-only push skips the
Rust build and invokes the existing qualified-artifact publisher. Do not add
`[skip ci]` to that publication commit: it would also skip the publisher.
Ensure the tested source branch contains the current target revision. If the
target moved, update and test the branch before merging.

## Media and agent checks

On this Linux route, `scripts/setup-media.sh /path/to/tools` installs a
checksum-verified FFmpeg 8 backend without root. FFmpeg remains an external
runtime with its own license. Substitute its paths below. Each test output
must be a new directory outside the checkout.

```sh
python3 evaluation/application_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --font /path/to/font.ttf --output /path/to/new-application-run
python3 evaluation/job_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --project /path/to/new-application-run/backup --output /path/to/new-job-run
python3 evaluation/media_matrix.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --output /path/to/new-matrix-run
python3 evaluation/combined_media_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --font /path/to/font.ttf --output /path/to/new-combined-run
python3 evaluation/color_memory_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --font /path/to/font.ttf --output /path/to/new-color-memory-run
python3 evaluation/source_preserve_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --large-source /path/to/new-color-memory-run/hlg.mp4 \
  --output /path/to/new-preservation-run
npm ci --ignore-scripts --prefix evaluation
node evaluation/agent_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/font.ttf \
  /path/to/new-agent-run "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
node evaluation/browser_smoke.mjs /path/to/chromium \
  /path/to/new-agent-run/review-set /path/to/new-browser-run \
  "$PWD/evaluation/node_modules/playwright"
node evaluation/preserve_agent_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/new-preservation-run/pq.mp4 \
  /path/to/new-preserving-agent-run "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
node evaluation/browser_smoke.mjs /path/to/chromium \
  /path/to/new-preserving-agent-run/planned-review /path/to/new-preserving-browser-run \
  "$PWD/evaluation/node_modules/playwright"
```

The application regression creates a two-minute source, a captioned 30-second
draft and a 31-second revision, then checks restore/reopen, byte-identical undo,
source corruption rejection, protection, rotation and portable backup. It
intentionally corrupts its original project at the end; use its intact `backup`
for the worker regression. That regression kills an actual worker, checks child
termination and reconciliation, retries, cancels and preserves the earlier
verified output. The matrix checks four rotations against upright pixels, HEVC
SDR, VFR and missing audio; it converts 10-bit PQ/HLG and accepts nonzero stream starts with decoded reference comparisons.
The official MCP SDK test produces four independent captioned outputs, checks
CLI/MCP replay equivalence, cached inspection, conflicts, policy removal,
artifact verification and backup reopening. Node is only a test dependency.
The combined matrix mixes PQ/HLG/SDR with burned captions and independently
measures paired light/audio bursts in a rotated 10-bit PQ/VFR input with HDR10
mastering metadata, nonzero container start and delayed audio. The browser check
serves only the chosen review directory on loopback, supports byte ranges and
tests actual Chromium playback/seeking, caption/manifest links and 1280/390/320px
layouts. It requires an installed Chromium or Chrome; no browser is needed at
application runtime. Viewport emulation does not certify iOS Safari or a phone.
The preservation regression checks exact decoded 10-bit YUV equality for PQ/HLG
lossless video, 640 distinct luma values, HDR10 static metadata, paired light/audio
bursts, explicit SDR conversion, lossless SDR video, preview tamper rejection and
atomic edit refusals. With the optional generated full-HD source, it also verifies
393 HLG frames under the 4GiB child limit. The preserving SDK trial freezes a
revision, checks CLI replay and verified master/preview retrieval, delivers the
bundle and reopens its policy from backup.
It also finds a phrase spanning two cues and verifies its playable source proxy,
runs paper-edit planning through CLI/MCP, refuses an unreviewed clipped cue
atomically, plays four verified source-context proxies with measured audio
offsets, checks plan dry-run/replay and invalidates review after cue or relevant
protection changes. It compares CLI/MCP status, checks protections on other
outputs and frozen review state, and retains cut decisions in backup. The planned-review browser check verifies frozen
output names/objectives/reasons as literal text, alongside playback and layout.

Optional local ASR needs CMake and C/C++ to build pinned whisper.cpp v1.9.4.
`scripts/setup-asr.sh /path/to/providers` verifies source revision and tiny.en
model SHA-256. Retain the provider build directory and its shared libraries.
It downloads no private media; model weights remain outside Git.

```sh
python3 evaluation/asr_smoke.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --whisper /path/to/providers/whisper/build/bin/whisper-cli \
  --model /path/to/providers/whisper/models/ggml-tiny.en.bin \
  --model-sha256 921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f \
  --output /path/to/new-asr-run
python3 evaluation/long_input.py \
  --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --font /path/to/font.ttf --output /path/to/new-hour-run
```

ASR speech generation uses `/usr/bin/ffmpeg` with the `flite` filter. The ASR
adapter itself uses the configured FFmpeg backend. The long-input benchmark
uses Linux `/proc` sampled process-tree RSS and a low-resolution generated
one-hour source. It does not establish 4K camera performance or hard host
resource reservations. Every harness preserves a current-run summary and
command ledger. Inspect outputs as well as test exit status.

## Release archive

When an integration token rejects draft creation, use the already authorized
repository connection to prepare the verified tag and draft, then rerun the
publisher. Keep verification intact. Test existing authorized access before
requesting another credential. The 0.3.1 publication exercised this route: the cloud
connection created metadata, and the Actions token verified/uploaded/published
the seven assets. Existing tags, targets and asset bytes are never overwritten.

`scripts/package.sh /path/to/new-release-directory` runs required Rust/schema
checks and creates a versioned native archive, installer, licenses, dependency
license declarations, compiler/platform/commit manifest and SHA256SUMS. Verify
and extract the archive; run `avw/install.sh /path/to/new-user-bin`. The installer
verifies the binary and refuses to overwrite an existing installation. Cargo,
Node and root are unnecessary on the destination host. The bundle excludes
FFmpeg, fonts and models. Native Ubuntu x86_64/ARM64 bundles are installed and exercised by CI; Debian 13 x86_64 also runs locally. Other OS builds need implementation and qualification.

CI runs native x86_64/ARM64 Rust/schema, application, worker, media, studio, audio, transfer, analysis, timeline, short 4K and official MCP checks, then retains each native bundle. Local ASR and one-hour measurements
are separate release qualification checks. Product roadmaps and historical
candidate results describe additional work; they are not runtime contracts.

## Expanded creator and analysis qualification

The focused range, caption and comparison checks also use fresh output paths:

```sh
python3 evaluation/inspect_range_smoke.py --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe --output /path/to/new-inspection-run
python3 evaluation/captions_extra_smoke.py --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe --font /path/to/font.ttf \
  --output /path/to/new-caption-run
node evaluation/compare_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/new-comparison-run \
  "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
node evaluation/creator_research_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/new-research-run \
  "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
python3 evaluation/caption_sidecar_smoke.py --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe --font /path/to/font.ttf \
  --output /path/to/new-sidecar-run
node evaluation/review_duration_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/chromium /path/to/new-review-duration-run
for task_smoke in mcp_media discovery provider_search thumbnail host_readiness; do
  node "evaluation/${task_smoke}_smoke.mjs" "$PWD/target/release/avw" \
    /path/to/ffmpeg /path/to/ffprobe "/path/to/new-${task_smoke}-run" \
    "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
done
for task_smoke in word_alignment translation delivery_batch; do
  node "evaluation/${task_smoke}_smoke.mjs" "$PWD/target/release/avw" \
    /path/to/ffmpeg /path/to/ffprobe /path/to/font.ttf \
    "/path/to/new-${task_smoke}-run" "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk"
done
python3 evaluation/subject_reframe_smoke.py --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe --output /path/to/new-reframe-run
python3 evaluation/audio_cleanup_smoke.py --avw "$PWD/target/release/avw" \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe --output /path/to/new-cleanup-run
node evaluation/review_compare_smoke.mjs "$PWD/target/release/avw" \
  /path/to/ffmpeg /path/to/ffprobe /path/to/chromium /path/to/new-review-comparison-run \
  "$PWD/evaluation/node_modules/playwright"
node evaluation/review_import_smoke.mjs "$PWD/target/release/avw" \
  /path/to/new-agent-run/project /path/to/new-browser-run/feedback-draft.json \
  "$PWD/evaluation/node_modules/@modelcontextprotocol/sdk" /path/to/new-review-import-run
```

These generated-media checks exercise Unicode cue joins, selected-marker
chapters, frozen delivery briefs and tamper rejection through CLI/MCP; exact
sidecar timing and pre-encode refusal; and explicit-duration review bounds with
a Chromium check of missing-timing fallback. They do not establish caption
accuracy, platform acceptance or physical-device appearance.

The same release-binary/backend arguments and fresh `--output` directories apply
to `evaluation/studio_smoke.py` (also `--font`), `audio_smoke.py`,
`transfer_smoke.py`, `analysis_smoke.py`, `timeline_smoke.py` and
`highres_smoke.py` (also `--font`). `evaluation/solo_smoke.py` checks protected
video and audio against disabled and enabled solo tracks using generated media,
including refusal of unsafe older snapshots. These exercise selective restore/reanalysis,
profiles/templates/libraries, three formats/language variants, frozen delivery,
review remapping, hash repair/backup/OTIO, measured ducking/fades/J/L cuts,
resumable scoped transfers, PTS/proxies/tracker/provider contracts and short
4K/60fps-to-full-HD rendering. Inspect summary.json and actual generated frames.
Transfer tests explicitly enable local development HTTP; production configuration
requires HTTPS and operator-approved hosts. Analysis provider fixtures are generated
executables and do not supply a semantic model. Local model/hour checks remain
separate from native CI; do not claim arbitrary camera/language/host support.

The 0.6.0 editing workflow check uses Tesseract 5 with English trained data
and the OpenTimelineIO 0.18.1 Python wheel. The test exercises the CLI and
request service with generated footage, a reference-library save and a
fresh project copy. Run it with the same media, font and output arguments
as the application smoke test.

```sh
python3 evaluation/editing_workflows_smoke.py --avw target/release/avw \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe \
  --font /path/to/font.ttf --output /path/to/new-workflow-run
```

The workflow also imports source captions from SRT and WebVTT, then reads
both exported formats against the edited master. To time 50 quote selections
on a 20,000-cue project, run [the quote benchmark](evaluation/quote_selects_performance.py)
with `--baseline` and `--candidate` pointing to release binaries, the same
FFmpeg paths and a fresh `--output` directory.

Pass `--benchmark` for three interleaved five-second section previews and
full two-minute exports. For the native Kdenlive 24.12 CLI trial, install the
`otio-kdenlive-adapter==0.0.3` Python wheel alongside OpenTimelineIO and pass
`--kdenlive /usr/bin/kdenlive`. This also requires `dbus-run-session`.

## Publish qualified artifacts

For source-view changes, run `evaluation/source_views_smoke.py` with the same
`--avw`, `--ffmpeg`, `--ffprobe` and fresh `--output` arguments as above. Then run
`evaluation/source_views_mcp_smoke.mjs` with the binary, media paths, that existing
output root and the official SDK directory. The media check validates cells and
clocks against independent decodes, bounded source decoder concurrency and one
preview output-validation decode. Use `evaluation/source_views_performance.py`
for an interleaved baseline/candidate comparison; follow its help and
[the measurement scope](docs/source-view-performance.md). Benchmark without a
concurrent build or render.

Update `.github/release-request.json` only for an intended release, binding its
version, full source commit, successful native qualification run and notes under
`docs/releases`. The publication workflow verifies both native jobs, required
functional summaries and archive/binary/source identities. For 0.3.1 this is
12 summaries on x86_64 and 11 on ARM64; the browser check is explicitly skipped
on ARM64. The 0.4.0 pipeline requires 35 summaries on x86_64 and 30 on ARM64,
including color/memory, preservation and newer creator-agent workflows; browser
suites run only on x86_64. The 0.5.0 pipeline adds source-view CLI/MCP checks,
requiring 36 summaries on x86_64 and 31 on ARM64. The 0.5.2 pipeline adds
fake-provider ASR cache and source-clock checks on both architectures and
observational duplicate-asset and ASR-audit comparisons on x86_64: 39 and 33
required summaries respectively. Local ASR
and one-hour
measurements remain separate. It uploads the exact
qualified assets through Actions, verifies existing asset bytes on retry, and
refuses to replace different assets or a different target. A published release
is immutable in this workflow. Run the public installer and official MCP trial
against the downloaded native binary, then record their evidence.
