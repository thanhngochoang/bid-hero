//! Turns timestamped RGBA frames into one animated WebP.

use webp_animation::{Encoder, EncoderOptions, EncodingConfig};

/// High enough that small UI text stays crisp.
const QUALITY: f32 = 85.0;

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct ClipWriter {
    encoder: Encoder,
    last: Option<Vec<u8>>,
    last_ms: i32,
    frames: usize,
}

impl ClipWriter {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let options = EncoderOptions {
            encoding_config: Some(EncodingConfig {
                method: 2, // Fast enough to keep up with the capture.
                ..EncodingConfig::new_lossy(QUALITY)
            }),
            ..Default::default()
        };
        let encoder = Encoder::new_with_options((width, height), options)
            .map_err(|e| format!("Could not start the WebP encoder: {e}"))?;
        Ok(Self { encoder, last: None, last_ms: -1, frames: 0 })
    }

    /// Add a frame. One identical to the previous frame just keeps that one on screen longer.
    pub fn push(&mut self, frame: Frame, at_ms: i32) -> Result<(), String> {
        if self.last.as_ref() == Some(&frame.rgba) {
            return Ok(());
        }
        // The encoder needs strictly increasing timestamps.
        let at_ms = at_ms.max(self.last_ms + 1);
        self.encoder
            .add_frame(&frame.rgba, at_ms)
            .map_err(|e| format!("Could not encode a frame: {e}"))?;
        self.last = Some(frame.rgba);
        self.last_ms = at_ms;
        self.frames += 1;
        Ok(())
    }

    /// The finished file and how many distinct frames it holds.
    pub fn finish(self, end_ms: i32) -> Result<(Vec<u8>, usize), String> {
        if self.frames == 0 {
            return Err("No frames were captured".into());
        }
        let webp = self
            .encoder
            .finalize(end_ms.max(self.last_ms + 1))
            .map_err(|e| format!("Could not finish the WebP file: {e}"))?;
        Ok((webp.to_vec(), self.frames))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use webp_animation::Decoder;

    fn solid(r: u8, g: u8, b: u8) -> Frame {
        Frame { width: 32, height: 16, rgba: [r, g, b, 255].repeat(32 * 16) }
    }

    #[test]
    fn repeated_frames_only_extend_the_previous_one() {
        let mut clip = ClipWriter::new(32, 16).unwrap();
        clip.push(solid(255, 0, 0), 0).unwrap();
        clip.push(solid(255, 0, 0), 125).unwrap();
        clip.push(solid(0, 0, 255), 250).unwrap();
        let (webp, frames) = clip.finish(1000).unwrap();

        assert_eq!(frames, 2);
        let decoded: Vec<_> = Decoder::new(&webp).unwrap().into_iter().collect();
        // The decoder reports when each frame ends.
        assert_eq!(decoded.iter().map(|f| f.timestamp()).collect::<Vec<_>>(), [250, 1000]);
        assert_eq!(decoded[0].dimensions(), (32, 16));
        let (first, second) = (&decoded[0].data()[..3], &decoded[1].data()[..3]);
        assert!(first[0] > 200 && first[2] < 60, "{first:?}");
        assert!(second[2] > 200 && second[0] < 60, "{second:?}");
    }

    #[test]
    fn frames_landing_on_the_same_millisecond_are_kept_in_order() {
        let mut clip = ClipWriter::new(32, 16).unwrap();
        clip.push(solid(255, 0, 0), 0).unwrap();
        clip.push(solid(0, 255, 0), 0).unwrap();
        assert_eq!(clip.finish(0).unwrap().1, 2);
    }

    #[test]
    fn an_empty_clip_is_an_error() {
        assert!(ClipWriter::new(32, 16).unwrap().finish(10).unwrap_err().contains("No frames"));
    }
}
