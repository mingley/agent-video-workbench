//! Signed 16-bit PCM transport and FFmpeg packet-clock validation.
use crate::{Error, Result, process::Control};
use std::io::BufRead;

fn invalid(message: &str) -> Error {
    Error::Invalid(format!("audio clock: {message}"))
}

#[derive(Clone, Copy)]
pub(crate) struct Format {
    pub rate: u32,
    pub channels: u16,
}

impl Format {
    pub const MONO_16K: Self = Self {
        rate: 16_000,
        channels: 1,
    };

    pub fn block_align(self) -> u16 {
        self.channels * 2
    }
}

// A framecrc record describes the timestamps and byte count of one PCM packet.
// The caller decides which continuous ranges it needs to verify.
pub(crate) fn packets(
    mut reader: impl BufRead,
    format: Format,
    byte_limit: u64,
    control: &mut dyn Control,
    mut accept: impl FnMut(i128, i128, u32) -> Result<()>,
) -> Result<()> {
    let layout = match format.channels {
        1 => "mono",
        2 => "stereo",
        _ => return Err(invalid("unsupported audio channel layout")),
    };
    let clock = format!("#tb 0: 1/{}", format.rate);
    let sample_rate = format!("#sample_rate 0: {}", format.rate);
    let channel_layout = format!("#channel_layout_name 0: {layout}");
    let expected = [
        clock.as_str(),
        "#media_type 0: audio",
        "#codec_id 0: pcm_s16le",
        &sample_rate,
        &channel_layout,
    ];
    let mut line = String::new();
    let mut bytes = 0_u64;
    let mut headers = [false; 5];
    let mut previous = None;
    let mut records = 0_u64;

    loop {
        line.clear();
        let count = reader
            .read_line(&mut line)
            .map_err(|_| invalid("cannot read audit"))?;
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(u64::try_from(count).map_err(|_| invalid("audit size overflow"))?)
            .ok_or_else(|| invalid("audit size overflow"))?;
        if bytes >= byte_limit || line.len() > 4096 || !line.ends_with('\n') {
            return Err(invalid("audit is too large or incomplete"));
        }
        let row = line.trim();
        if row.starts_with('#') {
            if let Some(index) = expected.iter().position(|header| *header == row) {
                if headers[index] || records != 0 {
                    return Err(invalid("duplicate or late audit header"));
                }
                headers[index] = true;
            } else if row.starts_with("#tb ")
                || row.starts_with("#media_type ")
                || row.starts_with("#codec_id ")
                || row.starts_with("#sample_rate ")
                || row.starts_with("#channel_layout_name ")
            {
                return Err(invalid("unexpected audit stream or format"));
            }
            continue;
        }
        if !headers.iter().all(|seen| *seen) {
            return Err(invalid("incomplete audit headers"));
        }
        let fields: Vec<_> = row.splitn(7, ',').map(str::trim).collect();
        let ["0", dts, pts, duration, size, checksum] = fields.as_slice() else {
            return Err(invalid("invalid audit packet"));
        };
        let dts: i128 = dts.parse().map_err(|_| invalid("invalid audit DTS"))?;
        let pts: i128 = pts.parse().map_err(|_| invalid("invalid audit PTS"))?;
        let duration: i128 = duration
            .parse()
            .map_err(|_| invalid("invalid audit duration"))?;
        let size: i128 = size
            .parse()
            .map_err(|_| invalid("invalid audit packet size"))?;
        let checksum = checksum
            .strip_prefix("0x")
            .filter(|s| s.len() == 8)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or_else(|| invalid("invalid audit checksum"))?;
        if dts != pts
            || duration <= 0
            || duration.checked_mul(i128::from(format.block_align())) != Some(size)
            || previous.is_some_and(|last| pts <= last)
        {
            return Err(invalid("invalid audit packet"));
        }
        accept(pts, duration, checksum)?;
        previous = Some(pts);
        records = records
            .checked_add(1)
            .ok_or_else(|| invalid("audit record count overflow"))?;
        if records.is_multiple_of(1024) {
            control.check()?;
        }
    }
    control.check()?;
    if records == 0 {
        return Err(invalid("audit has no audio packets"));
    }
    Ok(())
}

/// A seekable WAV with a known byte count.
pub(crate) fn wav(pcm: &[u8], format: Format) -> Result<Vec<u8>> {
    if pcm.is_empty() || !pcm.len().is_multiple_of(usize::from(format.block_align())) {
        return Err(invalid("excerpt contains no complete audio sample frames"));
    }
    let size = u32::try_from(pcm.len()).map_err(|_| invalid("audio excerpt is too large"))?;
    let riff = size
        .checked_add(36)
        .ok_or_else(|| invalid("audio excerpt is too large"))?;
    let mut wav = Vec::with_capacity(pcm.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&format.channels.to_le_bytes());
    wav.extend_from_slice(&format.rate.to_le_bytes());
    wav.extend_from_slice(&(format.rate * u32::from(format.block_align())).to_le_bytes());
    wav.extend_from_slice(&format.block_align().to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    wav.extend_from_slice(pcm);
    Ok(wav)
}
