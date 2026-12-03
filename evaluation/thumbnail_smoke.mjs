// Select thumbnail candidates from real frozen renders through CLI and MCP.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const [avw, ffmpeg, ffprobe, root, sdkRoot] = process.argv.slice(2);
if (!sdkRoot) throw new Error('Usage: thumbnail_smoke.mjs AVW FFMPEG FFPROBE NEW_ROOT SDK_ROOT');
const { Client } = await import(pathToFileURL(path.join(sdkRoot, 'dist/esm/client/index.js')));
const { StdioClientTransport } = await import(pathToFileURL(path.join(sdkRoot, 'dist/esm/client/stdio.js')));
fs.mkdirSync(root, { recursive: false });
const source = path.join(root, 'source.mp4');
const generated = spawnSync(ffmpeg, ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=800x450:r=30000/1001:d=3',
  '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000:duration=3', '-c:v', 'libx264',
  '-preset', 'ultrafast', '-pix_fmt', 'yuv420p', '-x264-params', 'colorprim=bt709:transfer=bt709:colormatrix=bt709',
  '-color_primaries', 'bt709', '-color_trc', 'bt709', '-colorspace', 'bt709', '-color_range', 'tv',
  '-c:a', 'aac', '-shortest', source], { encoding: 'utf8', timeout: 120000 });
if (generated.status !== 0) throw new Error(generated.stderr);
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const sourceHash = sha(source);
const ledger = [];
const client = new Client({ name: 'avw-thumbnail-selection', version: '1.0.0' });
const transport = new StdioClientTransport({ command: avw,
  args: ['--ffmpeg', ffmpeg, '--ffprobe', ffprobe, 'mcp', '--root', root], stderr: 'inherit' });
function writeJson(name, value) {
  const file = path.join(root, name);
  fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n');
  return file;
}
function cli(args, { probe = ffprobe, decoder = ffmpeg, env = process.env } = {}) {
  const run = spawnSync(avw, ['--ffmpeg', decoder, '--ffprobe', probe, '--workspace', root, ...args],
    { env, encoding: 'utf8', timeout: 120000, maxBuffer: 8 * 1024 * 1024 });
  if (run.status !== 0) throw new Error(`CLI failed: ${run.stderr} ${run.stdout}`);
  return JSON.parse(run.stdout).result;
}
function decode(args) {
  const run = spawnSync(ffmpeg, ['-v', 'error', '-xerror', ...args, '-pix_fmt', 'rgb24', '-f', 'rawvideo', '-'],
    { timeout: 120000, maxBuffer: 16 * 1024 * 1024 });
  if (run.status !== 0) throw new Error(run.stderr.toString());
  return run.stdout;
}
try {
  await client.connect(transport);
  async function call(request, expectOk = true) {
    const response = await client.callTool({ name: 'avw', arguments: request });
    const value = response.structuredContent ?? JSON.parse(response.content[0].text);
    ledger.push({ request, response: value });
    writeJson('commands.json', ledger);
    if (value.ok !== expectOk) throw new Error(JSON.stringify(value));
    return expectOk ? value.result : value.error;
  }
  await call({ command: 'create', project: 'project', name: 'Generated thumbnail candidates' });
  await call({ command: 'import', project: 'project', source: 'source.mp4', id: 'source',
    expectedRevision: 0, key: 'thumbnail-import-source' });
  await call({ command: 'assemble', project: 'project', expectedRevision: 1, key: 'thumbnail-assembly',
    edit: { outputId: 'candidate', name: 'Candidate', quality: 'lossless', allowReorder: true, cuts: [
      { id: 'outgoing', assetId: 'source', startMs: 1001, endMs: 2002 },
      { id: 'incoming', assetId: 'source', startMs: 0, endMs: 1001 },
    ] } });
  const job = await call({ command: 'render-start', project: 'project', sequence: 'candidate',
    expectedRevision: 2, key: 'thumbnail-render', noLaunch: true });
  const project = await call({ command: 'status', project: 'project' });
  await call({ command: 'apply', project: 'project', batch: { schemaVersion: '1.0.0', projectId: project.projectId,
    baseRevision: 2, idempotencyKey: 'thumbnail-later-rename', operations: [
      { id: 'rename', op: 'project.rename', params: { name: 'Later project' } },
    ] } });
  const worker = spawnSync(avw, ['worker', path.join(root, 'project')], { encoding: 'utf8', timeout: 300000 });
  if (worker.status !== 0) throw new Error(worker.stderr);
  const state = await call({ command: 'job-status', project: 'project', id: job.id });
  if (state.state !== 'succeeded') throw new Error(JSON.stringify(state));
  const master = await call({ command: 'artifact', project: 'project', id: job.id });
  const preview = await call({ command: 'artifact', project: 'project', id: job.id, preview: true });
  if (preview.role !== 'sdr-review-preview' || !preview.verified || !master.verified) throw new Error('Preview missing');
  const masterHash = sha(master.path);
  const previewHash = sha(preview.path);
  // Include neighboring frames after a nonzero seek, gaps, and the final frame.
  const selection = { schemaVersion: 1, atMs: [1499, 0, 534, 501, 568, 1936, 2001] };
  fs.mkdirSync(path.join(root, '100% review'));
  const request = { command: 'thumbnail-candidates', project: 'project', id: job.id,
    destination: '100% review/thumbnails-mcp', selection };
  const result = await call(request);
  const manifest = result.manifest;
  if (manifest.revision !== 2 || manifest.source.role !== 'sdr-review-preview'
      || manifest.source.sha256 !== previewHash || manifest.source.masterSha256 !== masterHash
      || JSON.stringify(manifest.candidates.map(item => item.requestedAtMs)) !== JSON.stringify(selection.atMs)
      || JSON.stringify(manifest.candidates.map(item => item.frameIndex)) !== JSON.stringify([44, 0, 16, 15, 17, 58, 59])
      || JSON.stringify(JSON.parse(fs.readFileSync(path.join(result.path, 'manifest.json')))) !== JSON.stringify(manifest)
      || fs.existsSync(path.join(result.path, 'thumbnails.incomplete'))) {
    throw new Error('Thumbnail manifest lost frozen timing or source identity: ' + JSON.stringify(manifest));
  }
  for (const candidate of manifest.candidates) {
    const actual = path.join(result.path, candidate.path);
    if (candidate.image.mimeType !== 'image/png' || sha(actual) !== candidate.image.sha256) {
      throw new Error('Thumbnail PNG hash is wrong');
    }
    const seconds = candidate.decodedTimestamp.value * candidate.decodedTimestamp.rate.denominator
      / candidate.decodedTimestamp.rate.numerator;
    if (Math.abs(seconds - candidate.frameIndex * 1001 / 30000) > 0.0000001) throw new Error('Decoded frame timestamp changed');
    const png = decode(['-i', actual, '-frames:v', '1']);
    const reference = decode(['-i', preview.path, '-vf', `select=eq(n\\,${candidate.frameIndex}),scale=w='min(1280,iw)':h='min(1280,ih)':force_original_aspect_ratio=decrease`,
      '-frames:v', '1']);
    if (!png.equals(reference)) throw new Error('Selected PNG differs from the decoded reference frame');
  }
  const selectionFile = writeJson('selection.json', selection);
  const cliResult = cli(['thumbnail-candidates', 'project', job.id, 'thumbnails-cli', '--request', selectionFile]);
  const jsonRequest = writeJson('request.json', { ...request, destination: 'thumbnails-json' });
  const jsonResult = cli(['request', jsonRequest]);
  if (JSON.stringify(cliResult.manifest) !== JSON.stringify(manifest)
      || JSON.stringify(jsonResult.manifest) !== JSON.stringify(manifest)) throw new Error('CLI/MCP thumbnail manifests differ');
  const frameRequest = { kind: 'review-frame', project: 'project', jobId: job.id, atMs: 501 };
  const inline = await client.callTool({ name: 'avw-media', arguments: frameRequest });
  const metadata = inline.structuredContent.result;
  const content = inline.content.find(block => block.type === 'image');
  const candidate = manifest.candidates.find(item => item.requestedAtMs === frameRequest.atMs);
  const inlineBytes = Buffer.from(content.data, 'base64');
  if (inline.isError || metadata.kind !== 'review-frame' || metadata.revision !== 2 || metadata.jobId !== job.id
      || metadata.sequenceId !== 'candidate' || metadata.artifactId !== manifest.artifactId
      || JSON.stringify(metadata.source) !== JSON.stringify(manifest.source)
      || JSON.stringify(metadata.decodedTimestamp) !== JSON.stringify(candidate.decodedTimestamp)
      || metadata.frameIndex !== 15 || metadata.requestedAtMs !== 501
      || metadata.width !== 768 || metadata.height !== 432 || metadata.bytes !== inlineBytes.length
      || metadata.sha256 !== createHash('sha256').update(inlineBytes).digest('hex')
      || content.mimeType !== 'image/png') {
    throw new Error('Inline review frame lost frozen render identity, dimensions or hash');
  }
  const inlinePath = path.join(root, 'inline.png');
  fs.writeFileSync(inlinePath, inlineBytes);
  const expectedRgb = decode(['-i', preview.path, '-vf', 'select=eq(n\\,15),scale=768:432', '-frames:v', '1']);
  if (!decode(['-i', inlinePath, '-frames:v', '1']).equals(expectedRgb)) {
    throw new Error('Inline review pixels differ from the independently decoded output frame');
  }
  const frameFile = writeJson('review-frame.json', frameRequest);
  const cliFrame = cli(['agent-media', '--request', frameFile]);
  if (JSON.stringify(cliFrame.metadata) !== JSON.stringify(metadata) || cliFrame.content.data !== content.data) {
    throw new Error('CLI and MCP review frames differ');
  }
  async function checkStrip(indices, edge, columns) {
    const media = { kind: 'review-strip', project: 'project', jobId: job.id, frameIndices: indices };
    const strip = await client.callTool({ name: 'avw-media', arguments: media });
    assert.equal(strip.isError, false, JSON.stringify(strip.structuredContent));
    const meta = strip.structuredContent.result;
    const block = strip.content.find(item => item.type === 'image');
    const bytes = Buffer.from(block.data, 'base64');
    const rows = Math.ceil(indices.length / columns);
    assert.equal(block.mimeType, 'image/png');
    assert.equal(meta.kind, 'review-strip');
    assert.equal(meta.revision, 2);
    assert.deepEqual(meta.frameRate, { numerator: 30000, denominator: 1001 });
    assert.equal(meta.artifactId, manifest.artifactId);
    assert.deepEqual(meta.source, manifest.source);
    assert.equal(meta.bytes, bytes.length);
    assert.ok(bytes.length <= 2 * 1024 * 1024);
    assert.equal(meta.sha256, createHash('sha256').update(bytes).digest('hex'));
    assert.deepEqual([meta.columns, meta.rows, meta.tileWidth, meta.tileHeight], [columns, rows, edge, edge * 9 / 16]);
    assert.deepEqual([meta.width, meta.height], [columns * meta.tileWidth, rows * meta.tileHeight]);
    assert.deepEqual(meta.tiles.map(tile => tile.frameIndex), indices);

    const file = path.join(root, `strip-${indices.length}.png`);
    fs.writeFileSync(file, bytes);
    const pixels = decode(['-i', file, '-frames:v', '1']);
    const expected = Buffer.alloc(meta.width * meta.height * 3); // Empty cells remain black.
    for (const [i, tile] of meta.tiles.entries()) {
      assert.deepEqual([tile.row, tile.column], [Math.floor(i / columns), i % columns]);
      const pts = tile.decodedTimestamp;
      assert.equal(pts.value * pts.rate.denominator * 30000, tile.frameIndex * 1001 * pts.rate.numerator);
      const reference = decode(['-i', preview.path, '-vf',
        `select=eq(n\\,${tile.frameIndex}),scale=${meta.tileWidth}:${meta.tileHeight}`, '-frames:v', '1']);
      for (let y = 0; y < meta.tileHeight; y++) {
        const offset = ((tile.row * meta.tileHeight + y) * meta.width + tile.column * meta.tileWidth) * 3;
        const stride = meta.tileWidth * 3;
        reference.copy(expected, offset, y * stride, (y + 1) * stride);
      }
    }
    assert.ok(pixels.equals(expected), 'strip pixels differ from independent full-video decoding');
    const mediaFile = writeJson(`strip-${indices.length}.json`, media);
    assert.deepEqual(cli(['agent-media', '--request', mediaFile]), { metadata: meta, content: block });
    if (indices.length > 2) {
      // Source files verified by the original render remain usable without packet hints.
      assert.deepEqual(cli(['agent-media', '--request', mediaFile], { probe: path.join(root, 'absent-ffprobe') }),
        { metadata: meta, content: block });
    }
    return media;
  }
  const boundaryRequest = await checkStrip([29, 30], 512, 2);
  await checkStrip([59, 30, 0, 29], 384, 2);
  await checkStrip([59, 30, 0, 29, 30], 256, 3);
  await checkStrip([0, 59, 15, 30, 29, 58, 14, 1], 256, 4);
  // Frames 0 and 15 in the opening shot seek to the same H.264 key packet.
  const decoder = path.join(root, 'count-decodes');
  const trace = path.join(root, 'decodes');
  fs.writeFileSync(decoder, '#!/bin/sh\nprintf d >> "$AVW_TEST_TRACE"\nexec "$AVW_TEST_DECODER" "$@"\n', { mode: 0o700 });
  const traced = { decoder, env: { ...process.env, AVW_TEST_TRACE: trace, AVW_TEST_DECODER: ffmpeg } };
  const sameKey = writeJson('same-key.json', { ...boundaryRequest, frameIndices: [0, 15] });
  const args = ['agent-media', '--request', sameKey];
  const shared = cli(args, traced);
  assert.equal(fs.readFileSync(trace, 'utf8'), 'd', 'wide same-key frames should share one decode');
  const separate = cli(args, { ...traced, probe: path.join(root, 'absent-ffprobe') });
  assert.deepEqual(separate, shared);
  assert.equal(fs.readFileSync(trace, 'utf8'), 'ddd', 'fallback should add two independent decodes');
  for (const frameIndices of [[0], Array(9).fill(0), [-1, 0], [59, 60]]) {
    const bad = await client.callTool({ name: 'avw-media', arguments: { ...boundaryRequest, frameIndices } });
    assert.ok(bad.isError);
    assert.ok(bad.content.every(item => item.type !== 'image'));
  }
  const first = path.join(result.path, manifest.candidates[0].path);
  const firstHash = sha(first);
  const existing = await call(request, false);
  if (!existing.message.includes('already exists') || sha(first) !== firstHash) throw new Error('Existing destination was overwritten');
  const invalid = await call({ ...request, destination: 'invalid', selection: { schemaVersion: 1, atMs: [2003] } }, false);
  if (!invalid.message.includes('outside') || fs.existsSync(path.join(root, 'invalid'))) throw new Error('Out-of-range timestamp was accepted');
  const duplicate = await call({ ...request, destination: 'duplicate', selection: { schemaVersion: 1, atMs: [0, 1] } }, false);
  if (!duplicate.message.includes('distinct') || fs.existsSync(path.join(root, 'duplicate'))) throw new Error('Duplicate output frame was accepted');
  const previewBytes = fs.readFileSync(preview.path);
  try {
    fs.writeFileSync(preview.path, 'tampered');
    const error = await call({ ...request, destination: 'tampered' }, false);
    if (!error.message.includes('bytes changed') || fs.existsSync(path.join(root, 'tampered'))) throw new Error('Changed preview was accepted');
    const failed = await client.callTool({ name: 'avw-media', arguments: frameRequest });
    if (!failed.isError || !failed.structuredContent.error.message.includes('bytes changed')
        || failed.content.some(block => block.type === 'image')) throw new Error('Changed preview returned an inline frame');
    const failedStrip = await client.callTool({ name: 'avw-media', arguments: boundaryRequest });
    assert.ok(failedStrip.isError && failedStrip.structuredContent.error.message.includes('bytes changed'));
    assert.ok(failedStrip.content.every(item => item.type !== 'image'));
  } finally { fs.writeFileSync(preview.path, previewBytes); }
  if ((await call({ command: 'status', project: 'project' })).revision !== 3
      || sha(source) !== sourceHash || sha(master.path) !== masterHash || sha(preview.path) !== previewHash) {
    throw new Error('Thumbnail extraction changed a project or source artifact');
  }
  writeJson('summary.json', { passed: true, officialMcpSdk: true, namedCliAndJsonEquivalent: true,
    frozenRevision: 2, currentRevision: 3, sourceRole: preview.role, candidates: selection.atMs.length,
    inlineCliAndMcpMatchFrozenFrame: true, orderedStripMatchesReferencePixelsAndPts: true,
    stripPreservesDuplicatesAndHandlesAbsentPacketHints: true, wideSameKeyFramesShareOneDecode: true,
    decodedPngMatchesReferenceFrames: true, exactFractionalRateDecodedPtsChecked: true, sourceAndRenderUnchanged: true,
    outOfRangeAndDuplicateFramesRejected: true, changedPreviewRejected: true, destinationNotOverwritten: true });
  console.log('Thumbnail candidates passed:', path.join(root, 'summary.json'));
} finally { await client.close(); }
