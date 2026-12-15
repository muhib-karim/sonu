// Re-export all audio components
mod device;
mod recorder;
mod resampler;
mod utils;
mod visualizer;

pub use device::{list_input_devices, list_output_devices, CpalDeviceInfo};
pub use recorder::AudioRecorder;
pub use resampler::FrameResampler;
pub use utils::{encode_wav_pcm16_mono, save_wav_file, write_file_atomic_0600};
pub use visualizer::AudioVisualiser;
