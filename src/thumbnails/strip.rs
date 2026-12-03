//! One ordered image of caller-selected frames from a frozen edit.
use super::{FrameOutput, MAX_CANDIDATES, Review, extract_frames, inline_metadata, invalid, seeks};
use crate::Result;
use agentcut_core::RationalTime;
use agentcut_render::FfmpegBackend;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

struct Tile {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    timestamp: RationalTime,
}

/// FFmpeg's ppm encoder writes exactly P6, a size line, 255, and packed RGB24.
/// Consume by pixel count so arbitrary pixel values cannot become delimiters.
fn read_tile(input: &mut &[u8], edge: usize, timestamp: RationalTime) -> Result<Tile> {
    let malformed = || invalid("invalid review strip RGB tile");
    let mut fields = input.splitn(4, |&byte| byte == b'\n');
    if fields.next() != Some(b"P6") {
        return Err(malformed());
    }
    let size =
        std::str::from_utf8(fields.next().ok_or_else(malformed)?).map_err(|_| malformed())?;
    let (w, h) = size.split_once(' ').ok_or_else(malformed)?;
    let dimension = |s: &str| {
        s.parse::<usize>()
            .ok()
            .filter(|v| (1..=edge).contains(v))
            .ok_or_else(malformed)
    };
    let (width, height) = (dimension(w)?, dimension(h)?);
    if fields.next() != Some(b"255") {
        return Err(malformed());
    }
    let (pixels, rest) = fields
        .next()
        .and_then(|payload| payload.split_at_checked(width * height * 3))
        .ok_or_else(malformed)?;
    *input = rest;
    Ok(Tile {
        width,
        height,
        rgb: pixels.to_vec(),
        timestamp,
    })
}

fn encode_sheet(width: usize, height: usize, rgb: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let encode_error =
        |e: png::EncodingError| invalid(format!("could not encode review strip: {e}"));
    let mut writer = encoder.write_header().map_err(encode_error)?;
    writer.write_image_data(rgb).map_err(encode_error)?;
    writer.finish().map_err(encode_error)?;
    Ok(bytes)
}

pub(crate) fn review_strip(
    root: &Path,
    job_id: &str,
    indices: &[i64],
    backend: &FfmpegBackend,
) -> Result<(Value, Vec<u8>)> {
    if !(2..=MAX_CANDIDATES).contains(&indices.len()) || indices.iter().any(|&n| n < 0) {
        return Err(invalid(
            "review-strip requires 2..8 nonnegative output frame indices",
        ));
    }
    let review = Review::open(root, job_id)?;
    let mut unique = indices.to_vec();
    unique.sort_unstable();
    unique.dedup();
    for &index in &unique {
        if RationalTime::new(index, review.frame_rate)
            .checked_cmp(review.duration)?
            .is_ge()
        {
            return Err(invalid(format!(
                "frame {index} is outside the frozen review video"
            )));
        }
    }
    // Even square tiles with incompressible pixels fit the inline 2 MiB budget.
    let (columns, edge) = match indices.len() {
        2 => (2, 512),
        3..=4 => (2, 384),
        count => (count.div_ceil(2), 256),
    };
    let rows = indices.len().div_ceil(columns);
    let mut frames = BTreeMap::new();
    for group in seeks::plan(&review, &unique, backend) {
        let selected = &unique[group];
        let (timestamps, bytes) =
            extract_frames(&review, selected, backend, FrameOutput::Tiles { edge })?;
        let mut input = bytes.as_slice();
        for (&index, timestamp) in selected.iter().zip(timestamps) {
            frames.insert(index, read_tile(&mut input, edge as usize, timestamp)?);
        }
        if !input.is_empty() {
            return Err(invalid("additional pixels after review strip tiles"));
        }
    }

    let first = &frames[&indices[0]];
    let (tile_width, tile_height) = (first.width, first.height);
    let (width, height) = (columns * tile_width, rows * tile_height);
    let mut rgb = vec![0; width * height * 3];
    let mut tiles = Vec::with_capacity(indices.len());
    for (slot, index) in indices.iter().enumerate() {
        let tile = &frames[index];
        if (tile.width, tile.height) != (tile_width, tile_height) {
            return Err(invalid("review frame dimensions changed within the strip"));
        }
        let (col, row) = (slot % columns, slot / columns);
        for (y, pixels) in tile.rgb.chunks_exact(tile_width * 3).enumerate() {
            let offset = ((row * tile_height + y) * width + col * tile_width) * 3;
            rgb[offset..offset + pixels.len()].copy_from_slice(pixels);
        }
        tiles.push(
            json!({"column":col,"row":row,"frameIndex":index,"decodedTimestamp":tile.timestamp}),
        );
    }
    let bytes = encode_sheet(width, height, &rgb)?;
    let frame_rate = review.frame_rate;
    let mut metadata = inline_metadata(review, &bytes, (columns.max(rows) * edge as usize) as u32)?;
    metadata["kind"] = json!("review-strip");
    metadata["frameRate"] = json!(frame_rate);
    metadata["columns"] = json!(columns);
    metadata["rows"] = json!(rows);
    metadata["tileWidth"] = json!(tile_width);
    metadata["tileHeight"] = json!(tile_height);
    metadata["tiles"] = json!(tiles);
    Ok((metadata, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentcut_core::RationalRate;

    #[test]
    fn reads_exactly_one_bounded_rgb_tile() {
        let at = RationalTime::new(0, RationalRate::frames(30).unwrap());
        let mut bytes = b"P6\n1 1\n255\n\nP6tail".as_slice();
        let tile = read_tile(&mut bytes, 512, at).unwrap();
        assert_eq!(tile.rgb, b"\nP6");
        assert_eq!(bytes, b"tail");
        for mut bad in [
            b"P6\n513 1\n255\nXYZ".as_slice(),
            b"P6\n1 1\n255\nXY",
            b"P6\n1 1\n65535\nXYZ",
            b"P5\n1 1\n255\nXYZ",
        ] {
            assert!(read_tile(&mut bad, 512, at).is_err());
        }
    }

    #[test]
    fn noisy_largest_strip_fits_inline_media_budget() {
        // Four square 384 px tiles have the largest RGB payload of any layout.
        let mut state = 0x1234_5678_u32;
        let rgb: Vec<u8> = (0..768 * 768 * 3)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let bytes = encode_sheet(768, 768, &rgb).unwrap();
        assert!(bytes.len() as u64 <= crate::mcp::MAX_IMAGE_BYTES);
        let image = super::super::png_metadata(&bytes, 768).unwrap();
        assert_eq!(image["width"], 768);
        assert_eq!(image["height"], 768);
    }
}
