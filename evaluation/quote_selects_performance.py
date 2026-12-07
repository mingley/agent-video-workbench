#!/usr/bin/env python3
"""Compare quote selection on the same 20,000-cue project with two AVW binaries."""

import argparse
import json
import statistics
import subprocess
import time
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('baseline', 'candidate', 'ffmpeg', 'ffprobe', 'output'):
        parser.add_argument('--' + name, required=True, type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    media = [
        '--ffmpeg',
        str(args.ffmpeg.resolve()),
        '--ffprobe',
        str(args.ffprobe.resolve()),
    ]

    def call(binary, command, **fields):
        document = {'command': command, 'project': 'project', **fields}
        p = subprocess.run(
            [binary.resolve(), *media, '--workspace', root, 'request', '-'],
            input=json.dumps(document).encode(),
            capture_output=True,
            timeout=120,
            check=False,
        )
        result = json.loads(p.stdout)
        assert p.returncode == 0 and result['ok'], result
        return result['result']

    source = root / 'program.mp4'
    subprocess.run(
        [
            args.ffmpeg,
            '-v',
            'error',
            '-f',
            'lavfi',
            '-i',
            'color=s=64x64:r=1:d=241',
            '-c:v',
            'libx264',
            '-threads',
            '1',
            source,
        ],
        check=True,
        timeout=60,
    )
    call(args.baseline, 'create', name='Quote lookup')
    call(
        args.baseline,
        'import',
        id='source',
        source=str(source),
        expectedRevision=0,
        key='import-original',
    )
    cues = [
        {
            'id': f'cue_{i}',
            'startMs': i * 12,
            'endMs': i * 12 + 10,
            'text': f'Interview caption {i}',
        }
        for i in range(20000)
    ]
    call(
        args.baseline,
        'transcript-import',
        expectedRevision=1,
        key='import-transcript',
        transcript={
            'assetId': 'source',
            'language': 'en',
            'provider': 'benchmark',
            'cues': cues,
        },
    )
    quotes = []
    for i in range(50):
        start = 17300 + 45 * i
        quotes.append(
            {
                'id': f'take_{i}',
                'assetId': 'source',
                'firstCueId': f'cue_{start}',
                'lastCueId': f'cue_{start + 2}',
                'selected': False,
                'reason': 'Audition passage',
            }
        )
    request = {
        'outputId': 'picks',
        'name': 'Picks',
        'brief': {'objective': 'Review passages'},
        'quotes': quotes,
    }

    def measure(binary):
        start = time.perf_counter()
        result = call(binary, 'quote-selects', expectedRevision=2, request=request)
        return (time.perf_counter() - start) * 1000, result

    _, expected = measure(args.baseline)
    assert measure(args.candidate)[1] == expected
    assert len(expected['quotes']) == 50 and all(len(q['cues']) == 3 for q in expected['quotes'])
    timings = {'baseline': [], 'candidate': []}
    for pair in range(7):
        order = ('baseline', 'candidate') if pair % 2 == 0 else ('candidate', 'baseline')
        for label in order:
            elapsed, result = measure(getattr(args, label))
            assert result == expected
            timings[label].append(round(elapsed, 2))
    report = {
        'pairs': 7,
        'cues': len(cues),
        'quotes': len(quotes),
        'elapsedMs': timings,
        'medianMs': {label: statistics.median(times) for label, times in timings.items()},
    }
    (root / 'summary.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report))


if __name__ == '__main__':
    main()
