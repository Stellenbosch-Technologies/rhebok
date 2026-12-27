use anyhow::Result;

pub const NATIVE_DIMS: usize = 768;

pub trait LocalModel: Send {
    fn embed_one(&mut self, prefixed: &str) -> Result<Vec<f32>>;
}

#[cfg(feature = "local-embed")]
pub use ort_gemma::OrtGemma;

#[cfg(feature = "local-embed")]
mod ort_gemma {
    use super::{LocalModel, NATIVE_DIMS};
    use crate::contexts::embedding::local_model::files;
    use anyhow::{anyhow, Context, Result};
    use ort::session::builder::GraphOptimizationLevel;
    use ort::session::Session;
    use ort::value::Tensor;
    use std::path::Path;
    use tokenizers::{Tokenizer, TruncationParams};

    const MODEL_FILE: &str = "model.onnx";
    const TOKENIZER_FILE: &str = "tokenizer.json";
    const MAX_TOKENS: usize = 2048;
    const FEATURE_WIDTH: usize = 512;
    const OUTPUT: &str = "sentence_embedding";

    pub struct OrtGemma {
        session: Session,
        tokenizer: Tokenizer,
    }

    fn ort_failure(what: &str) -> impl FnOnce(ort::Error) -> anyhow::Error + '_ {
        move |e| anyhow!("{what}: {e}")
    }

    impl OrtGemma {
        pub fn open(dir: &Path, intra_threads: Option<usize>) -> Result<OrtGemma> {
            files::verify(dir)?;
            let environment = crate::contexts::embedding::onnx::environment().map_err(|e| {
                anyhow!(
                    "{e} \u{2014} {}",
                    crate::contexts::embedding::onnx::RUNTIME_FIX
                )
            })?;
            let mut builder = Session::builder(&environment)
                .map_err(ort_failure("could not start an ONNX Runtime session"))?
                .with_optimization_level(GraphOptimizationLevel::Disable)
                .map_err(|e| anyhow!("could not configure the ONNX Runtime session: {e}"))?;
            if let Some(threads) = intra_threads {
                builder = builder
                    .with_intra_threads(threads)
                    .map_err(|e| anyhow!("could not configure the ONNX Runtime session: {e}"))?;
            }
            let session = builder
                .commit_from_file(dir.join(MODEL_FILE))
                .map_err(ort_failure("could not load the local embedding model"))?;
            let mut tokenizer = Tokenizer::from_file(dir.join(TOKENIZER_FILE))
                .map_err(|e| anyhow!("could not read the local model's tokenizer: {e}"))?;
            tokenizer
                .with_truncation(Some(TruncationParams {
                    max_length: MAX_TOKENS,
                    ..TruncationParams::default()
                }))
                .map_err(|e| anyhow!("could not configure the tokenizer: {e}"))?;
            tokenizer.with_padding(None);
            Ok(OrtGemma { session, tokenizer })
        }
    }

    fn empty_features() -> Result<Tensor<f32>> {
        Ok(Tensor::from_array((
            [0usize, FEATURE_WIDTH],
            Vec::<f32>::new(),
        ))?)
    }

    impl LocalModel for OrtGemma {
        fn embed_one(&mut self, prefixed: &str) -> Result<Vec<f32>> {
            let encoding = self
                .tokenizer
                .encode(prefixed, true)
                .map_err(|e| anyhow!("could not tokenize: {e}"))?;
            let ids: Vec<i64> = encoding.get_ids().iter().map(|&id| i64::from(id)).collect();
            let mask: Vec<i64> = encoding
                .get_attention_mask()
                .iter()
                .map(|&bit| i64::from(bit))
                .collect();
            let tokens = ids.len();
            let outputs = self
                .session
                .run(ort::inputs![
                    "input_ids" => Tensor::from_array(([1usize, tokens], ids))?,
                    "attention_mask" => Tensor::from_array(([1usize, tokens], mask))?,
                    "image_features" => empty_features()?,
                    "video_features" => empty_features()?,
                    "audio_features" => empty_features()?
                ])
                .context("the local embedding model failed to run")?;
            let (shape, data) = outputs[OUTPUT].try_extract_tensor::<f32>()?;
            anyhow::ensure!(
                shape.len() == 2 && shape[0] == 1 && shape[1] as usize == NATIVE_DIMS,
                "the local embedding model returned shape {shape:?}, not [1, {NATIVE_DIMS}]"
            );
            Ok(data.to_vec())
        }
    }
}
