use anyhow::Result;

pub fn normalize(v: Vec<f32>) -> Vec<f32> {
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return v;
    }
    v.into_iter().map(|x| x / norm).collect()
}

/// Matryoshka truncation: taking a prefix of the vector and renormalizing is valid
/// for models trained with Matryoshka loss (Qwen3-Embedding is).
pub fn fit_dimensions(v: Vec<f32>, dims: usize) -> Vec<f32> {
    let mut v = v;
    if v.len() > dims {
        v.truncate(dims);
    } else if v.len() < dims {
        v.resize(dims, 0.0);
    }
    normalize(v)
}

pub(crate) fn decode_vectors(
    raw: Vec<Vec<f32>>,
    expected: usize,
    dims: usize,
) -> Result<Vec<Vec<f32>>> {
    anyhow::ensure!(
        raw.len() == expected,
        "the endpoint returned {} embeddings for {} inputs",
        raw.len(),
        expected
    );
    raw.into_iter()
        .enumerate()
        .map(|(i, floats)| {
            anyhow::ensure!(
                !floats.is_empty(),
                "embedding {i} decoded to no floats; refusing to index a placeholder"
            );
            anyhow::ensure!(
                floats.len() >= dims,
                "model returned {} dimensions but {} are configured; lower \
                 `dimensions` in config or choose another model",
                floats.len(),
                dims
            );
            Ok(fit_dimensions(floats, dims))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_mismatch_is_refused() {
        let err = decode_vectors(vec![vec![1.0, 0.0]], 2, 2)
            .unwrap_err()
            .to_string();
        assert!(err.contains("1 embeddings for 2 inputs"), "{err}");
    }

    #[test]
    fn an_empty_vector_is_refused() {
        let err = decode_vectors(vec![vec![]], 1, 2).unwrap_err().to_string();
        assert!(err.contains("refusing to index a placeholder"), "{err}");
    }

    #[test]
    fn a_narrow_vector_is_refused_naming_both_widths() {
        let err = decode_vectors(vec![vec![1.0, 0.0]], 1, 512)
            .unwrap_err()
            .to_string();
        assert!(err.contains("2 dimensions") && err.contains("512"), "{err}");
    }

    #[test]
    fn a_good_batch_is_fitted_to_the_configured_width() {
        let out = decode_vectors(vec![vec![3.0, 4.0, 9.0]], 1, 2).unwrap();
        assert_eq!(out[0].len(), 2);
        let norm: f32 = out[0].iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6, "must be renormalised: {norm}");
    }
}
