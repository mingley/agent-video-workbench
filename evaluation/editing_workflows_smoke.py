"""Check a creator revision using generated media, real OCR and the OTIO reference library."""

import argparse
import hashlib
import json
import math
import os
import shutil
import statistics
import subprocess
import time
import xml.etree.ElementTree as ET
from array import array
from itertools import pairwise
from pathlib import Path

import opentimelineio as otio


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('avw', 'ffmpeg', 'ffprobe', 'font', 'output'):
        parser.add_argument('--' + arg, required=True, type=Path)
    parser.add_argument(
        '--kdenlive',
        type=Path,
        help='Also exercise the Kdenlive 24.12 CLI and its installed OTIO adapter',
    )
    parser.add_argument(
        '--benchmark',
        action='store_true',
        help='Compare three late previews with three full two-minute exports',
    )
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    binary = [
        str(args.avw.resolve()),
        '--ffmpeg',
        str(args.ffmpeg.resolve()),
        '--ffprobe',
        str(args.ffprobe.resolve()),
        '--workspace',
        str(root),
    ]

    def run(command, data=None):
        p = subprocess.run(command, input=data, capture_output=True, timeout=300, check=False)
        assert p.returncode == 0, (command, p.stdout[-1500:], p.stderr[-1500:])
        return p.stdout

    def call(command, ok=True, **fields):
        request = {'command': command, **fields}
        if command != 'agent-media':
            request.setdefault('project', 'project')
        p = subprocess.run(
            binary + ['request', '-'],
            check=False,
            input=json.dumps(request).encode(),
            capture_output=True,
            timeout=300,
        )
        result = json.loads(p.stdout)
        assert result['ok'] == ok, (command, result, p.stderr)
        return result['result'] if ok else result['error']

    def cli(*argv):
        return json.loads(run(binary + list(map(str, argv))))['result']

    def mcp(*requests):
        messages = [
            {
                'jsonrpc': '2.0',
                'id': 1,
                'method': 'initialize',
                'params': {'protocolVersion': '2025-11-25'},
            },
            {'jsonrpc': '2.0', 'method': 'notifications/initialized'},
        ]
        for i, request in enumerate(requests, start=2):
            messages.append(
                {
                    'jsonrpc': '2.0',
                    'id': i,
                    'method': 'tools/call',
                    'params': {'name': 'avw', 'arguments': request},
                }
            )
        wire = ''.join(json.dumps(m) + '\n' for m in messages).encode()
        responses = [
            json.loads(line) for line in run(binary + ['mcp', '--root', str(root)], wire).splitlines()
        ]
        assert len(responses) == 1 + len(requests)
        replies = [m['result']['structuredContent'] for m in responses[1:]]
        assert all(r['ok'] for r in replies), replies
        return [r['result'] for r in replies]

    def complete(job):
        run(binary + ['worker', str(root / 'project')])
        status = call('job-status', id=job['id'])
        assert status['state'] == 'succeeded', status
        return call('artifact', id=job['id'])

    font = root / 'font.ttf'
    shutil.copyfile(args.font, font)
    # The error string appears only in pixels. Each take has a distinct image
    # and tone. The last three seconds are intentionally still, black and quiet.
    sources = []
    for name, hue, frequency in [('a', 0, 440), ('b', 90, 660)]:
        video = root / f'take-{name}.mp4'
        sources.append(video)
        run(
            [
                args.ffmpeg,
                '-v',
                'error',
                '-f',
                'lavfi',
                '-i',
                'testsrc2=s=640x360:r=30:d=6',
                '-f',
                'lavfi',
                '-i',
                f'aevalsrc=0.25*sin(2*PI*{frequency}*t)*lt(t\\,3):s=48000:d=6',
                '-vf',
                f"hue=h={hue},drawbox=x=0:y=120:w=iw:h=90:c=white:t=fill,drawtext=fontfile='{font}':text='PERMISSION DENIED':fontcolor=black:fontsize=48:x=35:y=135:enable='between(t,1,2.8)',drawbox=c=black:t=fill:enable='gte(t,3)'",
                '-threads',
                '2',
                '-c:v',
                'libx264',
                '-x264-params',
                'colorprim=bt709:transfer=bt709:colormatrix=bt709',
                '-pix_fmt',
                'yuv420p',
                '-color_primaries',
                'bt709',
                '-color_trc',
                'bt709',
                '-colorspace',
                'bt709',
                '-color_range',
                'tv',
                '-c:a',
                'aac',
                video,
            ]
        )
    call('create', name='Revision fixture')
    for revision, (asset, file) in enumerate(
        [('take_a', sources[0]), ('take_b', sources[1]), ('font', font)]
    ):
        call('import', id=asset, source=str(file), expectedRevision=revision, key='import-' + asset)
    vtt = 'WEBVTT\n\nNOTE Reviewed text\n\nanswer\n00:00.450 --> 00:01.450 align:start\nStart the <i>demonstration</i>'
    srt = '\ufeff1\r\n00:00:02,250 --> 00:00:02,850\r\n<b>Then</b> finish'
    caption_file = root / 'source-captions.vtt'
    caption_file.write_text(vtt, encoding='utf-8')
    options = [
        '--language',
        'en',
        '--expected-revision',
        '3',
        '--key',
        'transcript-take-a',
    ]
    preview_import = cli('subtitle-import', 'project', 'take_a', caption_file, *options, '--dry-run')
    assert preview_import['dryRun'] and call('status')['revision'] == 3
    imported = cli('subtitle-import', 'project', 'take_a', caption_file, *options)
    assert imported['conversion']['notes'] == imported['conversion']['positionedCues'] == 1
    assert imported['documentSha256'] == hashlib.sha256(vtt.encode()).hexdigest()
    assert imported['transcriptSha256'] == preview_import['transcriptSha256']
    b_request = {
        'command': 'subtitle-import',
        'project': 'project',
        'assetId': 'take_b',
        'document': srt,
        'language': 'en',
        'expectedRevision': 4,
        'key': 'transcript-take-b',
    }
    b_import = mcp(b_request)[0]
    from_pipe = run(
        binary
        + [
            'subtitle-import',
            'project',
            'take_b',
            '-',
            '--language',
            'en',
            '--expected-revision',
            '4',
            '--key',
            'transcript-take-b',
        ],
        srt.encode(),
    )
    assert b_import == json.loads(from_pipe)['result'] == call(**b_request)
    assert b_import['cueCount'] == 1 and b_import['format'] == 'srt'

    quotes = {
        'outputId': 'selects',
        'name': 'Selected answers',
        'brief': {'objective': 'Compare both answers'},
        'quotes': [
            {
                'id': q,
                'assetId': asset,
                'firstCueId': '1' if asset == 'take_b' else 'answer',
                'selected': chosen,
                'reason': 'Reviewed take',
            }
            for q, asset, chosen in [
                ('second', 'take_b', True),
                ('alternate', 'take_a', False),
                ('first', 'take_a', True),
            ]
        ],
    }
    audition = call('quote-selects', expectedRevision=5, request=quotes)
    assert [cut['id'] for cut in audition['planRequest']['plan']['edit']['cuts']] == ['second', 'first']
    assert [q['cues'][0]['text'] for q in audition['quotes']] == [
        'Then finish',
        'Start the demonstration',
        'Start the demonstration',
    ]
    call(**audition['planRequest'])
    complete(call(**audition['quotes'][0]['previewRequest']))
    assert (
        call('quote-selects', ok=False, expectedRevision=4, request=quotes)['code']
        == 'E_REVISION_CONFLICT'
    )

    jobs = [
        cli(
            'screen-text',
            'project',
            asset,
            '--start-ms',
            '0',
            '--end-ms',
            '3000',
            '--sample-every-ms',
            '500',
            '--expected-revision',
            '5',
            '--key',
            'screen-' + asset,
            '--no-launch',
        )
        for asset in ('take_a', 'take_b')
    ]
    expected_runs = []
    for job in jobs:
        index = json.loads(Path(complete(job)['path']).read_text())
        asset_id = index['data']['assetId']
        previous = None
        for sample in index['data']['samples']:
            if 'permission denied' not in ' '.join(sample['text'].lower().split()):
                previous = None
                continue
            if previous is None or sample['requestedMs'] - previous != 500:
                expected_runs.append([asset_id, sample['sourceTimeMs'], sample['sourceTimeMs'], 1])
            else:
                expected_runs[-1][2] = sample['sourceTimeMs']
                expected_runs[-1][3] += 1
            previous = sample['requestedMs']
    found = cli('screen-search', 'project', 'permission  denied')
    assert {m['assetId'] for m in found['matches']} == {'take_a', 'take_b'}, found
    actual_runs = [
        [m['assetId'], m['sourceTimeMs'], m['lastObservedMs'], m['matchingSamples']]
        for m in found['matches']
    ]
    assert sorted(actual_runs) == sorted(expected_runs) and found['totalMatches'] == len(
        expected_runs
    ), found
    assert all(1000 <= m['sourceTimeMs'] < 2900 for m in found['matches']), found
    assert call('screen-search', query='missing text')['totalMatches'] == 0
    complete(call(**found['matches'][0]['previewRequest']))

    cuts = [
        {'id': 'first', 'assetId': 'take_a', 'startMs': 0, 'endMs': 2400},
        {'id': 'second', 'assetId': 'take_b', 'startMs': 2400, 'endMs': 6000},
    ]
    call(
        'compose',
        expectedRevision=5,
        key='compose-fixture',
        edit={
            'outputId': 'captioned',
            'name': 'Captioned',
            'width': 640,
            'height': 360,
            'fontSize': 30,
            'fontAssetId': 'font',
            'cuts': cuts,
        },
    )
    call(
        'assemble',
        expectedRevision=6,
        key='assembly-fixture',
        edit={'outputId': 'cuts', 'name': 'Cuts', 'cuts': cuts},
    )
    reference_times = []
    for name in ('captioned', 'cuts'):
        candidate = root / (name + '-preview.mp4')
        then = time.monotonic()
        preview = cli(
            'preview-range',
            'project',
            name,
            candidate,
            '--expected-revision',
            '7',
            '--start-frame',
            '33',
            '--end-frame',
            '84',
        )
        preview_ms = round((time.monotonic() - then) * 1000)
        assert preview['frameCount'] == 51 and not preview['globalLoudnessFinishPending']
        assert hashlib.sha256(candidate.read_bytes()).hexdigest() == preview['sha256']
        then = time.monotonic()
        job = call(
            'render-start', sequence=name, expectedRevision=7, key='render-' + name, noLaunch=True
        )
        master = Path(complete(job)['path'])
        render_ms = round((time.monotonic() - then) * 1000)

        if name == 'captioned':
            # The delivered captions use edited output time. Import into a project
            # holding that master to verify both formats against independent packets.
            call('create', project='roundtrip', name='Edited master captions')
            call(
                'import',
                project='roundtrip',
                id='master',
                source=str(master),
                expectedRevision=0,
                key='import-master',
            )
            for revision, ext in enumerate(('srt', 'vtt'), start=1):
                sidecar = master.parent / ('captions.' + ext)
                sidecar_result = cli(
                    'subtitle-import',
                    'roundtrip',
                    'master',
                    sidecar,
                    '--language',
                    'en',
                    '--expected-revision',
                    revision,
                    '--key',
                    'roundtrip-' + ext,
                )
                assert sidecar_result['cueCount'] == 2
                packets = json.loads(
                    run(
                        [
                            args.ffprobe,
                            '-v',
                            'error',
                            '-show_packets',
                            '-show_entries',
                            'packet=pts_time,duration_time',
                            '-of',
                            'json',
                            sidecar,
                        ]
                    )
                )['packets']
                for packet, phrase in zip(packets, ('Start the demonstration', 'Then finish'), strict=True):
                    hit = call(
                        'transcript-search',
                        project='roundtrip',
                        assetId='master',
                        query=phrase,
                        acrossCues=True,
                    )['items'][0]
                    start_ms = round(float(packet['pts_time']) * 1000)
                    assert hit['sourceStartMs'] == start_ms
                    assert hit['sourceEndMs'] == start_ms + round(float(packet['duration_time']) * 1000)
                    assert hit['matchedCues'][0]['text'] == phrase

        def pixels(file, vf):
            return run(
                [
                    args.ffmpeg,
                    '-v',
                    'error',
                    '-i',
                    file,
                    '-vf',
                    vf + ',setpts=PTS-STARTPTS,scale=160:90,format=gray',
                    '-an',
                    '-f',
                    'rawvideo',
                    '-threads',
                    '1',
                    '-',
                ]
            )

        a = pixels(master, 'trim=start_frame=33:end_frame=84')
        b = pixels(candidate, 'null')
        stride = 160 * 90
        assert len(a) == len(b) == stride * 51
        errors = [
            sum(abs(x - y) for x, y in zip(a[n : n + stride], b[n : n + stride])) / stride
            for n in range(0, len(a), stride)
        ]
        assert max(errors) < 3, (name, max(errors))

        def pcm(file, af):
            values = array('h')
            values.frombytes(
                run(
                    [
                        args.ffmpeg,
                        '-v',
                        'error',
                        '-i',
                        file,
                        '-vn',
                        '-af',
                        af,
                        '-ar',
                        '48000',
                        '-ac',
                        '1',
                        '-f',
                        's16le',
                        '-',
                    ]
                )
            )
            return values

        reference = pcm(master, 'atrim=start_sample=52800:end_sample=134400')
        actual = pcm(candidate, 'anull')
        assert len(reference) == 81600 and abs(len(actual) - len(reference)) <= 1024
        x, y = reference[1024:-1024], actual[1024 : len(reference) - 1024]
        corr = sum(a * b for a, b in zip(x, y)) / math.sqrt(
            sum(a * a for a in x) * sum(b * b for b in y)
        )
        assert corr > 0.98, (name, corr)
        reference_times.append(
            {
                'sequence': name,
                'previewMs': preview_ms,
                'renderAndRetrieveMs': render_ms,
                'maxFrameMeanLumaDifference': max(errors),
                'audioCorrelation': corr,
            }
        )
        if name == 'cuts':
            qc = cli('content-qc', 'project', job['id'], '--min-duration-ms', '750')
            for kind in ('freeze', 'black', 'silence'):
                tail = next(f for f in qc['findings'] if f['kind'] == kind and f['endMs'] >= 5950)
                assert 2900 <= tail['startMs'] <= 3110, tail
                call(**tail['reviewRequest'])
    # A one-frame range after a cut tests output boundaries and skipped inputs.
    via_mcp = mcp(
        {'command': 'screen-search', 'project': 'project', 'query': 'permission  denied'},
        {
            'command': 'preview-range',
            'project': 'project',
            'sequence': 'cuts',
            'destination': 'last-shot.mp4',
            'startFrame': 90,
            'endFrame': 91,
            'expectedRevision': 7,
        },
        {'command': 'quote-selects', 'project': 'project', 'expectedRevision': 7, 'request': quotes},
        {'command': 'content-qc', 'project': 'project', 'id': job['id'], 'minDurationMs': 750},
    )
    assert via_mcp[0]['totalMatches'] == found['totalMatches']
    assert via_mcp[1]['frameCount'] == 1 and via_mcp[1]['skippedLeadingFrames'] == 72
    assert via_mcp[2]['planRequest']['plan'] == audition['planRequest']['plan']
    assert via_mcp[3]['findings'] == qc['findings']
    bad = root / 'bad.mp4'
    for start, end, revision in [(0, 181, 7), (5, 5, 7), (0, 30, 6)]:
        call(
            'preview-range',
            ok=False,
            sequence='cuts',
            destination=str(bad),
            startFrame=start,
            endFrame=end,
            expectedRevision=revision,
        )
        assert not bad.exists()
    call(
        'preview-range',
        ok=False,
        sequence='cuts',
        destination=str(candidate),
        startFrame=1,
        endFrame=2,
        expectedRevision=7,
    )

    doc = json.loads(
        run(binary + ['--result-pointer', '/document', 'interchange-export', 'project', 'cuts'])
    )
    timeline = otio.adapters.read_from_string(json.dumps(doc), adapter_name='otio_json')
    assert [t.kind for t in timeline.tracks] == [
        'Video',
        'Audio',
    ] and timeline.duration().to_seconds() == 6
    # Move a linked picture/sound trim through a reference-library save and a fresh project copy.
    for track in timeline.tracks:
        clips = list(track.find_clips())
        assert len(clips) == 2
        before = clips[0].source_range
        trim = otio.opentime.RationalTime(0.4 * before.start_time.rate, before.start_time.rate)
        clips[0].source_range = otio.opentime.TimeRange(before.start_time + trim, before.duration - trim)
    edited = json.loads(otio.adapters.write_to_string(timeline, adapter_name='otio_json'))
    call('backup', destination='restored')
    returned = root / 'external.otio'
    returned.write_text(json.dumps(edited))
    cli(
        'interchange-import',
        'restored',
        'external',
        '--document',
        returned,
        '--expected-revision',
        '7',
        '--key',
        'import-external',
    )
    d = call('interchange-export', project='restored', sequence='external')['document']
    restored = otio.adapters.read_from_string(json.dumps(d), adapter_name='otio_json')
    assert [t.kind for t in restored.tracks] == ['Video', 'Audio']
    for track in restored.tracks:
        assert [
            (
                round(c.source_range.start_time.to_seconds(), 4),
                round(c.source_range.duration.to_seconds(), 4),
            )
            for c in track.find_clips()
        ] == [(0.4, 2.0), (2.4, 3.6)]
    assert call('status')['revision'] == 7
    summary = {
        'passed': True,
        'ocrSources': 2,
        'subtitleRoundTrips': ['srt', 'webvtt'],
        'reviewedDefects': ['black', 'freeze', 'silence'],
        'previewComparisons': reference_times,
        'referenceOTIO': otio.__version__,
    }
    if args.benchmark:
        call('backup', destination='benchmark')
        call(
            'assemble',
            project='benchmark',
            expectedRevision=7,
            key='benchmark-sequence',
            edit={
                'name': 'Two-minute sequence',
                'outputId': 'long',
                'allowReorder': True,
                'cuts': [
                    {'id': f'part{i}', 'assetId': 'take_a', 'startMs': 0, 'endMs': 6000}
                    for i in range(20)
                ],
            },
        )
        times = {'preview': [], 'export': []}
        for kind in ('preview', 'export', 'export', 'preview', 'preview', 'export'):
            then = time.monotonic()
            if kind == 'export':
                call('render', project='benchmark', sequence='long')
            else:
                part = call(
                    'preview-range',
                    project='benchmark',
                    sequence='long',
                    expectedRevision=8,
                    destination=f'benchmark-{len(times[kind])}.mp4',
                    startFrame=3435,
                    endFrame=3585,
                )
                assert part['skippedLeadingFrames'] == 3420 and part['frameCount'] == 150
            times[kind].append(time.monotonic() - then)
        summary['twoMinuteBenchmarkSeconds'] = times
        summary['medianRatio'] = statistics.median(times['export']) / statistics.median(times['preview'])
    if args.kdenlive:
        summary['kdenlive'] = kdenlive_trial(
            args.kdenlive.resolve(), args.ffmpeg.resolve(), root, doc, call
        )
    (root / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary))


def kdenlive_trial(editor, ffmpeg, root, document, call):
    """Exercise the legacy adapter through a native project trim and a real editor render."""
    call('backup', destination='kdenlive-project')
    directory = root / 'kdenlive-project'
    file = directory / 'cut.kdenlive'
    timeline = otio.adapters.read_from_string(json.dumps(document), adapter_name='otio_json')
    otio.adapters.write_to_file(timeline, str(file))
    xml = ET.parse(file)
    profile = xml.find('profile')
    assert (profile.get('frame_rate_num'), profile.get('frame_rate_den')) == ('30', '1')
    playlists = [p for p in xml.findall('playlist') if p.get('id') != 'main_bin' and p.findall('entry')]
    assert len(playlists) == 2
    for playlist in playlists:
        playlist.find('entry').set('in', '00:00:00.400')
    xml.write(file, encoding='utf-8', xml_declaration=True)

    env = dict(os.environ, QT_QPA_PLATFORM='offscreen', SDL_AUDIODRIVER='dummy')
    for key in ('XDG_CONFIG_HOME', 'XDG_CACHE_HOME', 'XDG_DATA_HOME', 'XDG_RUNTIME_DIR'):
        path = root / key
        path.mkdir(mode=0o700)
        env[key] = str(path)
    result = directory / 'result.mp4'
    with (root / 'kdenlive.log').open('wb') as log:
        subprocess.run(
            ['dbus-run-session', '--', editor, '--render', file, result],
            cwd=directory,
            env=env,
            stdout=log,
            stderr=subprocess.STDOUT,
            check=True,
            timeout=120,
        )
    audio = array('h')
    audio.frombytes(
        subprocess.check_output(
            [ffmpeg, '-v', 'error', '-i', result, '-vn', '-ac', '1', '-ar', '48000', '-f', 's16le', '-']
        )
    )
    # Check both source tones and the exact timeline position where the sound stops.
    for second, expected_hz in [(0.5, 440), (2.1, 660)]:
        chunk = audio[int(second * 48000) : int((second + 0.25) * 48000)]
        hz = 4 * sum(a < 0 <= b for a, b in pairwise(chunk))
        assert abs(hz - expected_hz) <= 8, (second, hz)
    last_tone = max(i for i, v in enumerate(audio) if abs(v) > 400) / 48000
    assert abs(last_tone - 2.6) < 0.05 and abs(len(audio) / 48000 - 5.6) < 0.05
    for second, moving in [(0.5, True), (4, False)]:
        image = subprocess.check_output(
            [
                ffmpeg,
                '-v',
                'error',
                '-ss',
                str(second),
                '-i',
                result,
                '-an',
                '-vf',
                'scale=80:45,format=gray',
                '-frames:v',
                '1',
                '-threads',
                '1',
                '-f',
                'rawvideo',
                '-',
            ]
        )
        assert len(image) == 3600 and (max(image) - min(image) > 50) == moving
    saved = otio.adapters.read_from_file(str(file))
    call(
        'interchange-import',
        project='kdenlive-project',
        id='external',
        document=json.loads(otio.adapters.write_to_string(saved, adapter_name='otio_json')),
        formatFromSequence='cuts',
        expectedRevision=7,
        key='kdenlive-reference',
    )
    restored = call('interchange-export', project='kdenlive-project', sequence='external')['document']
    finished = otio.adapters.read_from_string(json.dumps(restored), adapter_name='otio_json')
    assert sorted(t.kind for t in finished.tracks) == ['Audio', 'Video']
    for track in finished.tracks:
        assert [
            (
                round(c.source_range.start_time.to_seconds(), 3),
                round(c.source_range.duration.to_seconds(), 3),
            )
            for c in track.find_clips()
        ] == [(0.4, 2.0), (2.4, 3.6)]
    return {'passed': True, 'lastToneSeconds': last_tone, 'trimmedDurationSeconds': 5.6}


if __name__ == '__main__':
    main()
