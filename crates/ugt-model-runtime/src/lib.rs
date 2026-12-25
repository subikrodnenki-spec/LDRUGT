//! Запуск модели перевода на этом компьютере, без интернета.

mod gpu;
mod hardware;
mod llama;
mod offer;
mod opus;
mod package;
mod redist;
mod slot;

pub use hardware::{Card, Cuda, Hardware, free_space};
pub use llama::{LlamaModel, Pace};
pub use offer::{BOOSTER, FAST, Offer, RemoteFile, SMART};
pub use opus::{OpusModel, uses_gpu};
pub use package::{Manifest, ModelError, ModelFile, ModelPackage};
pub use slot::ModelSlot;
