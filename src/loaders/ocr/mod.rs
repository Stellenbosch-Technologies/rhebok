#[cfg(feature = "ocr")]
mod engine;
#[cfg(feature = "ocr")]
mod external;
#[cfg(feature = "ocr")]
mod layout;
#[cfg(feature = "ocr")]
mod oar;
#[cfg(all(feature = "ocr", target_os = "macos"))]
mod vision;

#[cfg(feature = "ocr")]
pub use engine::{engine_for, Engine, EngineError, EngineSettings, OcrLine, PageImage};
#[cfg(feature = "ocr")]
pub use layout::{page_text, with_unseen_lines};
