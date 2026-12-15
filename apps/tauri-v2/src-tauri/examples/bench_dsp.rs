use sonu_app_lib::audio_toolkit::audio::{encode_wav_pcm16_mono, AudioVisualiser, FrameResampler};
use sonu_app_lib::audio_toolkit::text::apply_custom_words;
use sonu_app_lib::audio_toolkit::vad::{SmoothedVad, VadFrame, VoiceActivityDetector};
use std::hint::black_box;
use std::time::{Duration, Instant};

struct PeriodicVad {
    step: usize,
}

impl VoiceActivityDetector for PeriodicVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> anyhow::Result<VadFrame<'a>> {
        let phase = self.step % 100;
        self.step += 1;
        // 40 voiced frames followed by 60 silence frames
        if phase < 40 {
            Ok(VadFrame::Speech(frame))
        } else {
            Ok(VadFrame::Noise)
        }
    }
}

fn median_ms(mut samples_ms: Vec<f64>) -> f64 {
    samples_ms.sort_by(|a, b| a.total_cmp(b));
    samples_ms[samples_ms.len() / 2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runs = 5;

    // 1. AudioVisualiser::feed (20,000 frames x 512 samples @ 48 kHz)
    let viz_frame: Vec<f32> = (0..512)
        .map(|i| 0.35 * (2.0 * std::f32::consts::PI * 880.0 * i as f32 / 48_000.0).sin())
        .collect();
    let mut viz_times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let mut viz = AudioVisualiser::new(48_000, 512, 16, 400.0, 4000.0);
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for _ in 0..20_000 {
            if let Some(b) = viz.feed(black_box(&viz_frame)) {
                acc += b[0];
            }
        }
        black_box(acc);
        viz_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // 2. FrameResampler 48 kHz -> 16 kHz (60s = 2,880,000 samples in 256-sample chunks)
    let audio_60s: Vec<f32> = (0..48_000 * 60)
        .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin())
        .collect();
    let mut resamp_times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let mut resampler = FrameResampler::new(48_000, 16_000, Duration::from_millis(30));
        let t0 = Instant::now();
        let mut count = 0usize;
        for chunk in audio_60s.chunks(256) {
            resampler.push(black_box(chunk), |f| count += f.len());
        }
        resampler.finish(|f| count += f.len());
        black_box(count);
        resamp_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // 3. SmoothedVad::push_frame (50,000 x 30ms frames = 1500s audio, prefill=15, hangover=15, onset=2)
    let vad_frame = vec![0.125f32; 480];
    let mut vad_times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let mut vad = SmoothedVad::new(Box::new(PeriodicVad { step: 0 }), 15, 15, 2);
        let t0 = Instant::now();
        let mut speech_samples = 0usize;
        for _ in 0..50_000 {
            if let Ok(VadFrame::Speech(s)) = vad.push_frame(black_box(&vad_frame)) {
                speech_samples += s.len();
            }
        }
        black_box(speech_samples);
        vad_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // 4. apply_custom_words (260-word transcript x 100 custom words, 50 iterations)
    let base_sentence = "Yesterday Smyth deployed Kubrenetes and Postgress on Tauri with Whispr and Paraket using Rusqlite and Tokiyo while reviewing GraphQL endpoints and TypeScrit bindings for Sonu audio resampling. ";
    let transcript = base_sentence.repeat(10);
    let custom_words: Vec<String> = [
        "Smith",
        "Kubernetes",
        "PostgreSQL",
        "Tauri",
        "Whisper",
        "Parakeet",
        "Moonshine",
        "Rusqlite",
        "Tokio",
        "GraphQL",
        "TypeScript",
        "SONU",
        "Silero",
        "Rubato",
        "RustFFT",
        "WebAssembly",
        "ONNX",
        "Vulkan",
        "CoreAudio",
        "PipeWire",
        "PulseAudio",
        "Wayland",
        "Anthropic",
        "OpenAI",
        "Deepgram",
        "Groq",
        "Ollama",
        "Llama",
        "Mistral",
        "Claude",
        "Gemini",
        "PyTorch",
        "TensorFlow",
        "HuggingFace",
        "Docker",
        "Podman",
        "Nginx",
        "Cloudflare",
        "Vercel",
        "Supabase",
        "Redis",
        "Kafka",
        "ClickHouse",
        "DuckDB",
        "SQLite",
        "Prometheus",
        "Grafana",
        "OpenTelemetry",
        "Datadog",
        "Sentry",
        "Tailwind",
        "Zustand",
        "Vitest",
        "Playwright",
        "ESLint",
        "Prettier",
        "Biome",
        "Cargo",
        "Clippy",
        "Rustfmt",
        "LLVM",
        "Clang",
        "CMake",
        "Ninja",
        "Bazel",
        "GitHub",
        "GitLab",
        "Bitbucket",
        "Linear",
        "Notion",
        "Slack",
        "Discord",
        "Figma",
        "Framer",
        "Stripe",
        "Twilio",
        "SendGrid",
        "Postmark",
        "Resend",
        "Auth0",
        "Clerk",
        "Okta",
        "Keycloak",
        "Vault",
        "Consul",
        "Nomad",
        "Terraform",
        "Pulumi",
        "Ansible",
        "Packer",
        "Vagrant",
        "Helm",
        "ArgoCD",
        "FluxCD",
        "Istio",
        "Envoy",
        "Cilium",
        "Calico",
        "Traefik",
        "Caddy",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let mut text_times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t0 = Instant::now();
        let mut total_len = 0usize;
        for _ in 0..50 {
            let out = apply_custom_words(black_box(&transcript), black_box(&custom_words), 0.18);
            total_len += out.len();
        }
        black_box(total_len);
        text_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // 5. WAV PCM16 mono encoding (60s @ 16 kHz = 960,000 samples, 20 iterations)
    let wav_samples: Vec<f32> = (0..16_000 * 60)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin())
        .collect();
    let mut wav_times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for _ in 0..20 {
            let bytes = encode_wav_pcm16_mono(black_box(&wav_samples), 16_000)?;
            total_bytes += bytes.len();
        }
        black_box(total_bytes);
        wav_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    println!("=== SONU OPTIMIZED BENCHMARKS (release, fat LTO) ===");
    println!("visualizer_20k_frames_ms: {:.3}", median_ms(viz_times));
    println!(
        "resampler_60s_48k_to_16k_ms: {:.3}",
        median_ms(resamp_times)
    );
    println!("smoothed_vad_50k_frames_ms: {:.3}", median_ms(vad_times));
    println!(
        "custom_words_50x260w_100dict_ms: {:.3}",
        median_ms(text_times)
    );
    println!("wav_encode_20x60s_16k_ms: {:.3}", median_ms(wav_times));
    Ok(())
}
