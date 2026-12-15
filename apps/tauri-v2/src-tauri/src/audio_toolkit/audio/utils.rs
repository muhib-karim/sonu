use anyhow::Result;
use log::debug;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Encodes mono `f32` PCM samples in `[-1.0, 1.0]` into a standard 16-bit
/// PCM RIFF/WAVE byte buffer in a single exact-sized allocation.
pub fn encode_wav_pcm16_mono(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>> {
    let data_bytes_usize = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| anyhow::anyhow!("WAV sample buffer size overflow"))?;
    let data_bytes = u32::try_from(data_bytes_usize)
        .map_err(|_| anyhow::anyhow!("WAV payload exceeds 4 GiB RIFF limit"))?;
    let riff_chunk_size = data_bytes
        .checked_add(36)
        .ok_or_else(|| anyhow::anyhow!("WAV RIFF header size overflow"))?;
    let byte_rate = sample_rate
        .checked_mul(2)
        .ok_or_else(|| anyhow::anyhow!("WAV byte rate overflow"))?;

    let mut buf = vec![0u8; 44 + data_bytes_usize];
    // RIFF header
    buf[0..4].copy_from_slice(b"RIFF");
    buf[4..8].copy_from_slice(&riff_chunk_size.to_le_bytes());
    buf[8..12].copy_from_slice(b"WAVE");
    // fmt subchunk (PCM, 1 channel, 16-bit)
    buf[12..16].copy_from_slice(b"fmt ");
    buf[16..20].copy_from_slice(&16u32.to_le_bytes());
    buf[20..22].copy_from_slice(&1u16.to_le_bytes());
    buf[22..24].copy_from_slice(&1u16.to_le_bytes());
    buf[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    buf[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    buf[32..34].copy_from_slice(&2u16.to_le_bytes());
    buf[34..36].copy_from_slice(&16u16.to_le_bytes());
    // data subchunk
    buf[36..40].copy_from_slice(b"data");
    buf[40..44].copy_from_slice(&data_bytes.to_le_bytes());

    for (dst, &sample) in buf[44..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(samples.iter())
    {
        let clamped = sample.clamp(-1.0, 1.0);
        *dst = ((clamped * 32767.0) as i16).to_le_bytes();
    }

    Ok(buf)
}

/// Atomically writes `bytes` to `path` via a unique sibling `.tmp` file with
/// owner-only permissions (`0600` on Unix), then renames into place.
pub fn write_file_atomic_0600(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path: PathBuf = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    let write_result = (|| -> Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        drop(file);
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_result
}

/// Save audio samples as a 16 kHz mono 16-bit PCM WAV file atomically with
/// private (`0600` on Unix) permissions.
pub async fn save_wav_file<P: AsRef<Path>>(file_path: P, samples: &[f32]) -> Result<()> {
    let bytes = encode_wav_pcm16_mono(samples, 16000)?;
    write_file_atomic_0600(file_path.as_ref(), &bytes)?;
    debug!("Saved WAV file: {:?}", file_path.as_ref());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_wav_matches_hound_reader_and_clamps_extremes() -> Result<()> {
        let input = [-2.5f32, -1.0, -0.5, 0.0, 0.5, 1.0, 2.5];
        let wav = encode_wav_pcm16_mono(&input, 16_000)?;
        assert_eq!(wav.len(), 44 + input.len() * 2);

        let mut reader = hound::WavReader::new(std::io::Cursor::new(&wav))?;
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 16_000);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(spec.sample_format, hound::SampleFormat::Int);

        let decoded: Vec<i16> = reader
            .samples::<i16>()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        assert_eq!(
            decoded,
            vec![-32767, -32767, -16383, 0, 16383, 32767, 32767]
        );
        Ok(())
    }

    #[test]
    fn atomic_0600_write_sets_owner_only_mode() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sonu_atomic_wav_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("clip.wav");
        let wav = encode_wav_pcm16_mono(&[0.0, 0.25, -0.25], 16_000)?;
        write_file_atomic_0600(&target, &wav)?;
        assert_eq!(fs::read(&target)?, wav);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(&dir);
        Ok(())
    }
}
