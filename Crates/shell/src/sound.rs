//! The startup sound, made from sines when it is needed: no file to ship.
use std::f32::consts::TAU;

const RATE: u32 = 44_100;
const SECONDS: f32 = 3.6;

/// A soft pad that swells, then two quiet bells. As a whole WAV file.
pub fn wav() -> Vec<u8> {
    let n = (RATE as f32 * SECONDS) as u32;
    let mut out = Vec::with_capacity(44 + n as usize * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + n * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    // Plain 16-bit mono.
    for v in [16u32, 0x0001_0001, RATE, RATE * 2, 0x0010_0002] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let swell = (t / 0.9).min(1.0).powi(2) * ((SECONDS - t) / 1.8).clamp(0.0, 1.0).powi(2);
        let pad: f32 = [220.0, 329.63, 440.0, 554.37].iter().map(|f| (TAU * f * t).sin() + 0.5 * (TAU * f * 1.003 * t).sin()).sum();
        let bell = |at: f32, f: f32| {
            let t = t - at;
            if t < 0.0 {
                return 0.0;
            }
            (t / 0.012).min(1.0) * (-t * 3.2).exp() * ((TAU * f * t).sin() + 0.25 * (TAU * f * 2.0 * t).sin())
        };
        let end = ((SECONDS - t) / 0.2).clamp(0.0, 1.0);
        let v = pad * 0.025 * swell + (bell(0.9, 880.0) + bell(1.35, 1318.5)) * 0.09 * end;
        out.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_is_a_short_quiet_wav_that_starts_and_ends_in_silence() {
        let w = wav();
        assert_eq!((&w[..4], &w[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
        let s: Vec<i16> = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak > 3000 && peak < 16000, "{peak}");
        assert!(s[0] == 0 && s[s.len() - 1].unsigned_abs() < 50);
    }
}
