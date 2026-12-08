//! A small open-source embedding model that runs on the box: no paid API, no GPU, about 30 MB.
//!
//! It is a Model2Vec "static" model (minishlab/potion-base-8M, MIT): the text is cut into BERT word pieces, every
//! piece has one learned vector, and the text's vector is their average. Memory recall uses it once its
//! files are on the box and falls back to the built-in hashed vectors until then (or when the policy
//! forbids the one-time download).

use crate::hindsight_memory::embed_256d;
use crate::voice_engine::{download_pinned, PinnedFile};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use unicode_normalization::UnicodeNormalization;

/// Model2Vec cuts a text to its first 512 pieces unless the model's config says otherwise.
const DEFAULT_MAX_TOKENS: usize = 512;

/// Where a similarity starts to count as "about the same thing". Hashed and neural vectors sit on different scales.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cut {
    /// A memory is a meaning match for the question.
    pub semantic: f32,
    /// A memory inside the asked time span is relevant enough to start the time search from.
    pub temporal: f32,
    /// Two memories are linked as similar.
    pub link: f32,
}

/// Measured on the benchmark in `tests/fixtures`: with 0.2, nine of twelve unrelated questions still got an answer
/// (their best hashed match reaches 0.41); at 0.3 it is four, without losing a single answer. Two unrelated memories
/// can collide to 0.38 in 256 hashed slots, so the link floor sits at 0.5.
const HASHED_CUT: Cut = Cut { semantic: 0.3, temporal: 0.1, link: 0.5 };
/// Hindsight's own floors for neural embeddings are 0.3, 0.1 and 0.7. For this model the weakest tenth of right answers
/// scores 0.31 and the best unrelated match 0.26, so 0.3 keeps nearly every answer and lets three of twelve unrelated
/// questions through (the old vectors let four). Its links between memories read lower than the 0.7 of bigger models.
const STATIC_CUT: Cut = Cut { semantic: 0.3, temporal: 0.1, link: 0.55 };

/// The embedder memory uses right now: the local model when loaded, the hashed stand-in otherwise.
#[derive(Clone)]
pub(crate) struct Embedder {
    model: Option<Arc<StaticModel>>,
    cut: Cut,
}

static LOADED: Mutex<Option<Arc<StaticModel>>> = Mutex::new(None);

pub fn current_name() -> &'static str {
    current().name()
}

pub(crate) fn current() -> Embedder {
    match LOADED.lock().ok().and_then(|g| g.clone()) {
        Some(model) => Embedder { model: Some(model), cut: STATIC_CUT },
        None => Embedder::hashed(),
    }
}

impl Embedder {
    pub(crate) fn hashed() -> Self {
        Embedder { model: None, cut: HASHED_CUT }
    }

    #[cfg(test)]
    pub(crate) fn of(model: StaticModel) -> Self {
        Embedder { model: Some(Arc::new(model)), cut: STATIC_CUT }
    }

    #[cfg(test)]
    pub(crate) fn with_cut(self, cut: Cut) -> Self {
        Embedder { cut, ..self }
    }

    pub(crate) fn vec(&self, text: &str) -> Vec<f32> {
        match &self.model {
            Some(m) => m.encode(text),
            None => embed_256d(text).to_vec(),
        }
    }

    /// Which kind of vectors memory is using, as the memory screen and the proof scripts report it.
    pub(crate) fn name(&self) -> &'static str {
        if self.model.is_some() { "local model" } else { "built-in" }
    }

    pub(crate) fn cut(&self) -> Cut {
        self.cut
    }
}

pub(crate) fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ---- the model ----

pub(crate) struct StaticModel {
    vocab: HashMap<String, u32>,
    unk: Option<u32>,
    prefix: String,
    max_word_chars: usize,
    lowercase: bool,
    strip_accents: bool,
    clean_text: bool,
    chinese_spaced: bool,
    dim: usize,
    table: Vec<f32>,
    mapping: Option<Vec<u32>>,
    weights: Option<Vec<f32>>,
    normalize: bool,
    max_tokens: Option<usize>,
    /// Median length of the vocabulary's pieces: the library first cuts a text to `max_tokens` times this many characters.
    median_piece: usize,
}

impl StaticModel {
    /// Builds the model from the three files of a Model2Vec folder.
    pub(crate) fn from_files(tokenizer_json: &[u8], safetensors: &[u8], config_json: &[u8]) -> Result<Self, String> {
        let tok: Value = serde_json::from_slice(tokenizer_json).map_err(|e| format!("tokenizer.json: {e}"))?;
        let cfg: Value = serde_json::from_slice(config_json).map_err(|e| format!("config.json: {e}"))?;
        let (m, n) = (&tok["model"], &tok["normalizer"]);
        if m["type"] != "WordPiece" || n["type"] != "BertNormalizer" {
            return Err("only BERT WordPiece tokenizers are supported".into());
        }
        let vocab: HashMap<String, u32> = m["vocab"]
            .as_object()
            .ok_or("tokenizer.json has no vocabulary")?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), u32::try_from(v.as_u64()?).ok()?)))
            .collect();
        let ids = vocab.values().max().map_or(0, |&m| m as usize + 1);
        let lowercase = n["lowercase"].as_bool().unwrap_or(true);

        let max_tokens = match &cfg["max_length"] {
            Value::Null if cfg.get("max_length").is_none() => Some(DEFAULT_MAX_TOKENS),
            Value::Null => None,
            v => Some(v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("bad max_length in config.json")?),
        };

        let tensors = read_safetensors(safetensors)?;
        let emb = ["embeddings", "0", "embedding.weight"].iter().find_map(|k| tensors.get(*k)).ok_or("no embeddings tensor")?;
        let &[rows, dim] = emb.shape.as_slice() else { return Err("embeddings are not 2-D".into()) };
        let table = floats(emb)?;
        if dim == 0 || table.len() != rows * dim {
            return Err("embeddings do not match their shape".into());
        }
        let weights = tensors.get("weights").map(floats).transpose()?;
        let mapping = tensors.get("mapping").map(token_rows).transpose()?;
        let bad = match &mapping {
            Some(map) => map.iter().take(ids).any(|&r| r as usize >= rows) || (map.len() < ids && ids > rows),
            None => ids > rows,
        };
        if bad {
            return Err("the tokenizer has more pieces than the model has vectors".into());
        }
        let mut lens: Vec<usize> = vocab.keys().map(|k| k.chars().count()).collect();
        lens.sort_unstable();
        let median_piece = match lens.len() {
            0 => 1,
            n if n % 2 == 1 => lens[n / 2],
            n => (lens[n / 2 - 1] + lens[n / 2]) / 2,
        };
        Ok(StaticModel {
            unk: m["unk_token"].as_str().and_then(|u| vocab.get(u)).copied(),
            prefix: m["continuing_subword_prefix"].as_str().unwrap_or("##").to_string(),
            max_word_chars: m["max_input_chars_per_word"].as_u64().unwrap_or(100) as usize,
            lowercase,
            strip_accents: n["strip_accents"].as_bool().unwrap_or(lowercase),
            clean_text: n["clean_text"].as_bool().unwrap_or(true),
            chinese_spaced: n["handle_chinese_chars"].as_bool().unwrap_or(true),
            vocab,
            dim,
            table,
            mapping,
            weights,
            normalize: cfg["normalize"].as_bool().unwrap_or(true),
            max_tokens,
            median_piece,
        })
    }

    /// Average of the pieces' vectors (unknown pieces left out), scaled to length 1.
    pub(crate) fn encode(&self, text: &str) -> Vec<f32> {
        let mut sum = vec![0.0_f32; self.dim];
        let mut used = 0_usize;
        let text = match self.max_tokens.and_then(|m| text.char_indices().nth(m.saturating_mul(self.median_piece))) {
            Some((end, _)) => &text[..end],
            None => text,
        };
        for tok in self.token_ids(text).into_iter().take(self.max_tokens.unwrap_or(usize::MAX)).filter(|&t| Some(t) != self.unk) {
            let row = self.mapping.as_ref().and_then(|m| m.get(tok as usize)).map_or(tok as usize, |&r| r as usize);
            let Some(vec) = self.table.get(row * self.dim..(row + 1) * self.dim) else { continue };
            let scale = self.weights.as_ref().and_then(|w| w.get(tok as usize)).copied().unwrap_or(1.0);
            sum.iter_mut().zip(vec).for_each(|(s, v)| *s += v * scale);
            used += 1;
        }
        sum.iter_mut().for_each(|s| *s /= used.max(1) as f32);
        if self.normalize {
            let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
            sum.iter_mut().for_each(|s| *s /= norm);
        }
        sum
    }

    fn token_ids(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        let mut piece = String::new();
        for word in self.words(text) {
            let chars: Vec<char> = word.chars().collect();
            let from = out.len();
            let mut start = 0;
            while start < chars.len() && chars.len() <= self.max_word_chars {
                // Longest piece first, as BERT's WordPiece does.
                let found = (start + 1..=chars.len()).rev().find_map(|end| {
                    piece.clear();
                    if start > 0 {
                        piece.push_str(&self.prefix);
                    }
                    piece.extend(&chars[start..end]);
                    self.vocab.get(piece.as_str()).map(|&id| (id, end))
                });
                let Some((id, end)) = found else { break };
                out.push(id);
                start = end;
            }
            if start < chars.len() {
                // One piece of the word is unknown, so the whole word is.
                out.truncate(from);
                out.extend(self.unk);
            }
        }
        out
    }

    /// BERT's normalizer and pre-tokenizer: control characters dropped, accents stripped, lower-cased,
    /// split on spaces, and every punctuation mark or CJK character standing alone.
    fn words(&self, text: &str) -> Vec<String> {
        let text: String = if self.strip_accents { text.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect() } else { text.to_string() };
        let (mut words, mut cur) = (Vec::new(), String::new());
        for c in text.chars() {
            if self.clean_text && (c == '\0' || c == '\u{fffd}' || (c.is_control() && !c.is_whitespace()) || is_invisible(c)) {
                continue;
            }
            if c.is_whitespace() || is_punctuation(c) || (self.chinese_spaced && is_cjk(c)) {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
                if !c.is_whitespace() {
                    words.push(c.to_string());
                }
            } else if self.lowercase {
                cur.extend(c.to_lowercase());
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        words
    }
}

// shortcut: Rust has no general-category lookup, so the non-ASCII punctuation and invisible format marks are the
// common ones (Latin-1, General Punctuation, CJK and full-width forms, soft hyphens, zero-width spaces, byte-order
// marks) written out; upgrade if a model needs more.
fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(c, '\u{a1}' | '\u{a7}' | '\u{ab}' | '\u{b6}' | '\u{b7}' | '\u{bb}' | '\u{bf}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205e}')
        || matches!(c, '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301f}' | '\u{30fb}' | '\u{fe10}'..='\u{fe19}' | '\u{fe30}'..='\u{fe52}' | '\u{fe54}'..='\u{fe61}')
        // Full-width forms: only the punctuation among them (not the full-width $ + < = > ^ ` | ~).
        || matches!(c, '\u{ff01}'..='\u{ff03}' | '\u{ff05}'..='\u{ff0a}' | '\u{ff0c}'..='\u{ff0f}' | '\u{ff1a}' | '\u{ff1b}' | '\u{ff1f}' | '\u{ff20}' | '\u{ff3b}'..='\u{ff3d}' | '\u{ff3f}' | '\u{ff5b}' | '\u{ff5d}' | '\u{ff5f}'..='\u{ff65}')
}

/// Format and private-use characters BERT's cleaner drops: soft hyphen, zero-width spaces and joiners,
/// direction marks, word joiners, the byte-order mark.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{e000}'..='\u{f8ff}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4e00..=0x9fff | 0x3400..=0x4dbf | 0x20000..=0x2a6df | 0x2a700..=0x2b73f | 0x2b740..=0x2b81f | 0x2b820..=0x2ceaf | 0xf900..=0xfaff | 0x2f800..=0x2fa1f)
}

// ---- reading safetensors (an 8-byte length, a JSON header, then the raw tensors) ----

struct Tensor<'a> {
    dtype: String,
    shape: Vec<usize>,
    data: &'a [u8],
}

fn read_safetensors(bytes: &[u8]) -> Result<HashMap<String, Tensor<'_>>, String> {
    let head_len = usize::try_from(u64::from_le_bytes(bytes.get(..8).ok_or("model file is too short")?.try_into().unwrap())).map_err(|e| e.to_string())?;
    let body = 8usize.checked_add(head_len).filter(|&b| b <= bytes.len()).ok_or("model header is cut off")?;
    let header: Value = serde_json::from_slice(&bytes[8..body]).map_err(|e| format!("model header: {e}"))?;
    let mut out = HashMap::new();
    for (name, t) in header.as_object().ok_or("model header is not an object")? {
        if name == "__metadata__" {
            continue;
        }
        let at = |i: usize| t["data_offsets"][i].as_u64().and_then(|v| usize::try_from(v).ok());
        let (s, e) = (at(0).ok_or("bad tensor offset")?, at(1).ok_or("bad tensor offset")?);
        let data = (s <= e).then(|| bytes.get(body + s..body + e)).flatten().ok_or("tensor is cut off")?;
        let shape = t["shape"].as_array().ok_or("tensor has no shape")?.iter().filter_map(|d| d.as_u64().map(|d| d as usize)).collect();
        out.insert(name.clone(), Tensor { dtype: t["dtype"].as_str().unwrap_or("").to_string(), shape, data });
    }
    Ok(out)
}

fn floats(t: &Tensor) -> Result<Vec<f32>, String> {
    Ok(match t.dtype.as_str() {
        "F32" => t.data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect(),
        "F64" => t.data.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap()) as f32).collect(),
        "F16" => t.data.chunks_exact(2).map(|b| half(u16::from_le_bytes(b.try_into().unwrap()))).collect(),
        other => return Err(format!("unsupported tensor type {other}")),
    })
}

fn token_rows(t: &Tensor) -> Result<Vec<u32>, String> {
    let rows: Option<Vec<u32>> = match t.dtype.as_str() {
        "I32" => t.data.chunks_exact(4).map(|b| u32::try_from(i32::from_le_bytes(b.try_into().unwrap())).ok()).collect(),
        "I64" => t.data.chunks_exact(8).map(|b| u32::try_from(i64::from_le_bytes(b.try_into().unwrap())).ok()).collect(),
        other => return Err(format!("unsupported mapping type {other}")),
    };
    rows.ok_or_else(|| "mapping has a negative row".to_string())
}

/// IEEE half precision to f32.
fn half(h: u16) -> f32 {
    let (exp, frac) = (i32::from((h >> 10) & 0x1f), f32::from(h & 0x3ff));
    let v = match exp {
        0 => frac * 2f32.powi(-24),
        31 if frac == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    };
    if h >> 15 == 1 { -v } else { v }
}

// ---- getting the files onto the box ----

/// Where the model's files live under the data folder.
pub(crate) fn model_dir(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("models").join("embed")
}

const FILES: [&str; 3] = ["tokenizer.json", "model.safetensors", "config.json"];

/// minishlab/potion-base-8M at one exact commit (MIT; distilled from BAAI/bge-base-en-v1.5 on C4). A model update upstream
/// cannot change what a box loads: size and SHA-256 are checked before a file is kept.
const PINS: [PinnedFile; 3] = [
    PinnedFile { url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/tokenizer.json", sha256: "e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50", size: 683666, path: "tokenizer.json", label: "" },
    PinnedFile { url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/model.safetensors", sha256: "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2", size: 30236760, path: "model.safetensors", label: "" },
    PinnedFile { url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/config.json", sha256: "2a6ac0e9aaa356a68a5688070db78fc3a464fefe85d2f06a1905ce3718687553", size: 202, path: "config.json", label: "" },
];

fn load_dir(dir: &Path) -> Result<StaticModel, String> {
    let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"));
    StaticModel::from_files(&read(FILES[0])?, &read(FILES[1])?, &read(FILES[2])?)
}

/// Fetches the pinned files (a no-op when they are already there and match), then loads them.
fn prepare(dir: &Path, pins: &[PinnedFile], may_download: bool) -> Result<StaticModel, String> {
    if may_download {
        for pin in pins {
            download_pinned(pin, &dir.join(pin.path), |_| Ok(()))?;
        }
    }
    load_dir(dir)
}

/// Starts the model in the background: downloads it once (unless the workspace policy forbids outside
/// fetches) and switches memory over when it is ready. Until then memory keeps using hashed vectors.
/// `ERGON_EMBED_MODEL=off` keeps it off (the proof scripts compare both).
pub fn start(data_dir: &Path) {
    if std::env::var("ERGON_EMBED_MODEL").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
        return;
    }
    let policy = crate::load_workspace_policy(data_dir);
    let may_download = !(policy.block_outbound_fetch || policy.profile == "air_gapped");
    let dir = model_dir(data_dir);
    std::thread::spawn(move || match prepare(&dir, &PINS, may_download) {
        Ok(model) => *LOADED.lock().unwrap() = Some(Arc::new(model)),
        Err(e) => eprintln!("[ergon] embedding model not ready ({e}); memory keeps using its built-in word vectors"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model with nine pieces and four dimensions: price and estimate lean the same way, invoice and pdf do not.
    fn tiny(extra: &[(&str, &str, &[usize], Vec<u8>)], normalize: bool) -> Result<StaticModel, String> {
        tiny_with(extra, &format!(r#"{{"normalize": {normalize}}}"#))
    }

    fn tiny_with(extra: &[(&str, &str, &[usize], Vec<u8>)], config: &str) -> Result<StaticModel, String> {
        let tok = r###"{"normalizer":{"type":"BertNormalizer","clean_text":true,"handle_chinese_chars":true,"strip_accents":null,"lowercase":true},
            "model":{"type":"WordPiece","unk_token":"[UNK]","continuing_subword_prefix":"##","max_input_chars_per_word":100,
            "vocab":{"[UNK]":0,"estimate":1,"price":2,"##s":3,"pdf":4,"cafe":5,",":6,"invoice":7,"##d":8}}}"###;
        let rows: [[f32; 4]; 9] = [[0.0; 4], [1.0, 0.2, 0.0, 0.0], [0.9, 0.3, 0.0, 0.0], [0.0; 4], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0; 4], [0.0, 1.0, 0.0, 0.1], [0.0; 4]];
        let mut tensors: Vec<(&str, &str, &[usize], Vec<u8>)> = vec![("embeddings", "F32", &[9, 4], rows.iter().flatten().flat_map(|f| f.to_le_bytes()).collect())];
        tensors.extend_from_slice(extra);
        let (mut header, mut data) = (serde_json::Map::new(), Vec::new());
        for (name, dtype, shape, bytes) in &tensors {
            header.insert(name.to_string(), serde_json::json!({"dtype": dtype, "shape": shape, "data_offsets": [data.len(), data.len() + bytes.len()]}));
            data.extend_from_slice(bytes);
        }
        let head = serde_json::to_vec(&header).unwrap();
        let file: Vec<u8> = [(head.len() as u64).to_le_bytes().to_vec(), head, data].concat();
        StaticModel::from_files(tok.as_bytes(), &file, config.as_bytes())
    }

    #[test]
    fn text_is_cut_into_word_pieces_the_way_bert_does() {
        let m = tiny(&[], true).unwrap();
        assert_eq!(m.token_ids("Estimates"), vec![1, 3], "a plural splits into estimate + ##s");
        assert_eq!(m.token_ids("CAFÉ"), vec![5], "accents are stripped and case is dropped");
        assert_eq!(m.token_ids("price, pdf"), vec![2, 6, 4], "punctuation stands alone");
        assert_eq!(m.token_ids("invoiced zzzz"), vec![7, 8, 0], "an unknown word is one unknown piece, a known split is kept");
        assert_eq!(m.token_ids("estimatez"), vec![0], "one bad piece makes the whole word unknown");
        assert_eq!(m.token_ids("価格"), vec![0, 0], "every CJK character stands alone");
    }

    #[test]
    fn vectors_have_length_one_and_similar_texts_sit_close() {
        let m = tiny(&[], true).unwrap();
        let (a, b, c) = (m.encode("price estimates"), m.encode("estimate price"), m.encode("invoice pdf"));
        assert!((cosine(&a, &a) - 1.0).abs() < 1e-5);
        assert!(cosine(&a, &b) > 0.95, "{}", cosine(&a, &b));
        assert!(cosine(&a, &c) < 0.3, "{}", cosine(&a, &c));
        assert!(m.encode("zzzz qqqq").iter().all(|x| *x == 0.0), "nothing known gives the zero vector, which matches nothing");
        assert_eq!(tiny(&[], false).unwrap().encode("estimate"), vec![1.0, 0.2, 0.0, 0.0], "an unnormalised model keeps its raw average");
    }

    #[test]
    fn weights_and_mapping_change_the_average() {
        let f = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let weights = f(&[1.0, 2.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        let m = tiny(&[("weights", "F32", &[9], weights)], false).unwrap();
        assert_eq!(m.encode("estimate price")[0], 1.0, "price is weighted away, the average still divides by both pieces");
        let mapping: Vec<u8> = [0i32, 1, 1, 3, 4, 5, 6, 7, 8].iter().flat_map(|i| i.to_le_bytes()).collect();
        let m = tiny(&[("mapping", "I32", &[9], mapping)], false).unwrap();
        assert_eq!(m.encode("price"), vec![1.0, 0.2, 0.0, 0.0], "price now reads estimate's row");
    }

    #[test]
    fn invisible_marks_and_full_width_punctuation_are_handled_like_the_reference_library() {
        let m = tiny(&[], true).unwrap();
        assert_eq!(m.token_ids("estimate\u{200b}s"), vec![1, 3], "a zero-width space vanishes, it does not split the word");
        assert_eq!(m.token_ids("\u{feff}price inv\u{ad}oice"), vec![2, 7], "a byte-order mark and a soft hyphen vanish");
        assert_eq!(m.token_ids("price\u{ff0c}pdf"), vec![2, 0, 4], "a full-width comma stands alone");
        assert_eq!(m.token_ids("price\u{ff04}pdf"), vec![0], "a full-width dollar sign is a symbol, not punctuation");
    }

    #[test]
    fn the_models_own_length_limit_is_used() {
        let long = "price invoice pdf cafe";
        assert_eq!(tiny(&[], false).unwrap().encode(long), tiny_with(&[], r#"{"normalize": false, "max_length": 8192}"#).unwrap().encode(long));
        let cut = tiny_with(&[], r#"{"normalize": false, "max_length": 2}"#).unwrap();
        assert_eq!(cut.encode(long), cut.encode("price in"), "the text is first cut to 2 x the median piece length (4) = 8 characters, as the reference library does");
        let none = tiny_with(&[], r#"{"normalize": false, "max_length": null}"#).unwrap();
        assert_eq!(none.encode(long), tiny(&[], false).unwrap().encode(long), "null means no limit");
        assert!(tiny_with(&[], r#"{"max_length": "a lot"}"#).is_err());
    }

    #[test]
    fn the_pinned_files_name_one_commit_on_an_allowed_host_with_full_hashes() {
        for (pin, name) in PINS.iter().zip(FILES) {
            assert_eq!(pin.path, name);
            assert!(crate::voice_engine::validate_model_download_url(pin.url).is_ok(), "{}", pin.url);
            assert!(pin.url.contains("/resolve/") && !pin.url.contains("/resolve/main/"), "pinned to a commit, not a branch");
            assert!(pin.sha256.len() == 64 && pin.sha256.chars().all(|c| c.is_ascii_hexdigit()) && pin.size > 0);
        }
    }

    #[test]
    fn half_precision_numbers_are_read_correctly() {
        assert_eq!((half(0x3c00), half(0xc000), half(0x0000)), (1.0, -2.0, 0.0));
        assert_eq!(half(0x0001), 2f32.powi(-24));
        assert!(half(0x7c00).is_infinite() && half(0x7e00).is_nan());
    }

    #[test]
    fn broken_files_are_refused_not_crashed_on() {
        assert!(StaticModel::from_files(b"{}", b"", b"{}").is_err());
        assert!(tiny(&[("mapping", "I32", &[1], 99i32.to_le_bytes().to_vec())], true).is_err(), "a row past the table");
        let bad_dtype = tiny(&[("weights", "BF16", &[9], vec![0; 18])], true);
        assert!(bad_dtype.is_err_and(|e| e.contains("BF16")));
        let mut cut = Vec::new();
        cut.extend_from_slice(&1000u64.to_le_bytes());
        assert!(read_safetensors(&cut).is_err(), "a header longer than the file");
        assert!(read_safetensors(&[1, 2, 3]).is_err());
    }

    #[test]
    fn the_embedder_falls_back_to_hashed_vectors_with_their_own_floors() {
        let h = Embedder::hashed();
        assert_eq!(h.vec("estimate price").len(), 256);
        let (a, b) = (h.cut(), Embedder::of(tiny(&[], true).unwrap()).cut());
        assert_ne!((a.semantic, a.link), (b.semantic, b.link), "each kind of vector has its own floors");
        assert!(prepare(Path::new("/nonexistent/embed"), &[], false).is_err(), "no files, no model, no crash");
    }

    // ---- the recall benchmark: `ERGON_EMBED_BENCH_DIR=<model folder> cargo test --release real_model -- --ignored --nocapture` ----

    fn at(sorted: &[f32], p: f32) -> f32 {
        sorted[((sorted.len() - 1) as f32 * p).round() as usize]
    }

    /// Recall@1/3/5 and mean reciprocal rank over the questions, plus how many unrelated questions still got an answer.
    fn score(emb: &Embedder, b: &Value, now: u64) -> [f32; 6] {
        let items: Vec<crate::hindsight_memory::HindsightItem> = b["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let at = now - (m["days_ago"].as_f64().unwrap() * crate::hindsight_dates::DAY_MS as f64) as u64;
                crate::hindsight_memory::HindsightItem {
                    id: m["id"].as_str().unwrap().into(),
                    kind: m["kind"].as_str().unwrap().into(),
                    content: m["content"].as_str().unwrap().into(),
                    entities: m["entities"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().into()).collect(),
                    confidence: 0.85,
                    proof_count: 1,
                    source_session_id: "main".into(),
                    superseded_by: None,
                    occurred_start_ms: None,
                    occurred_end_ms: None,
                    created_ms: at,
                    updated_ms: at,
                }
            })
            .collect();
        let (mut hits, mut mrr, mut asked) = ([0.0_f32; 3], 0.0_f32, 0.0_f32);
        for q in b["questions"].as_array().unwrap().iter().chain(b["timed"].as_array().unwrap()) {
            let gold = q["gold"][0].as_str().unwrap();
            let found = crate::hindsight_recall::rank(items.clone(), q["q"].as_str().unwrap(), now, 5, emb);
            let place = found.iter().position(|i| i.id == gold).map(|p| p + 1);
            asked += 1.0;
            for (h, k) in hits.iter_mut().zip([1, 3, 5]) {
                *h += f32::from(u8::from(place.is_some_and(|p| p <= k)));
            }
            mrr += place.map_or(0.0, |p| 1.0 / p as f32);
        }
        let stray = b["unrelated"].as_array().unwrap().iter().filter(|q| !crate::hindsight_recall::rank(items.clone(), q.as_str().unwrap(), now, 5, emb).is_empty()).count();
        [hits[0] / asked, hits[1] / asked, hits[2] / asked, mrr / asked, stray as f32, b["unrelated"].as_array().unwrap().len() as f32]
    }

    #[test]
    fn the_benchmark_questions_are_answerable_and_the_time_ones_fall_inside_their_window() {
        let b: Value = serde_json::from_str(include_str!("../tests/fixtures/memory_recall_bench.json")).unwrap();
        let now = b["now_ms"].as_u64().unwrap();
        let day = |id: &str| b["memories"].as_array().unwrap().iter().find(|m| m["id"] == id).map(|m| now - (m["days_ago"].as_f64().unwrap() * crate::hindsight_dates::DAY_MS as f64) as u64);
        for q in b["questions"].as_array().unwrap().iter().chain(b["timed"].as_array().unwrap()) {
            assert!(day(q["gold"][0].as_str().unwrap()).is_some(), "{q}");
        }
        for q in b["timed"].as_array().unwrap() {
            let (from, to) = crate::hindsight_dates::date_span(q["q"].as_str().unwrap(), now).expect("a time phrase");
            let at = day(q["gold"][0].as_str().unwrap()).unwrap();
            assert!((from..=to).contains(&at), "{q} is outside its window");
        }
        let hashed = score(&Embedder::hashed(), &b, now);
        println!("hashed vectors: @1 {:.2} @3 {:.2} @5 {:.2} MRR {:.2}, unrelated answered {}/{}", hashed[0], hashed[1], hashed[2], hashed[3], hashed[4], hashed[5]);
    }

    #[test]
    #[ignore = "needs the real model files: set ERGON_EMBED_BENCH_DIR to a folder with tokenizer.json, model.safetensors and config.json"]
    fn real_model_finds_what_hashed_vectors_miss() {
        let dir = std::env::var("ERGON_EMBED_BENCH_DIR").expect("ERGON_EMBED_BENCH_DIR");
        let started = std::time::Instant::now();
        let model = load_dir(Path::new(&dir)).unwrap();
        println!("loaded in {:?}, {} dimensions, {} pieces", started.elapsed(), model.dim, model.vocab.len());
        let texts: Vec<String> = (0..1000).map(|i| format!("Memory {i}: Ruth Kim prices change requests for Brookfield and wants the manufacturer's drawings attached to every one.")).collect();
        let timed = std::time::Instant::now();
        let total: f32 = texts.iter().map(|t| model.encode(t)[0]).sum();
        println!("1000 memories embedded in {:?} (checksum {total:.3})", timed.elapsed());
        let b: Value = serde_json::from_str(include_str!("../tests/fixtures/memory_recall_bench.json")).unwrap();
        let now = b["now_ms"].as_u64().unwrap();

        // Same vectors as the reference Python library (the folder holds its output as parity.json).
        if let Ok(text) = std::fs::read_to_string(Path::new(&dir).join("parity.json")) {
            let p: Value = serde_json::from_str(&text).unwrap();
            let worst = p["texts"].as_array().unwrap().iter().zip(p["vectors"].as_array().unwrap()).map(|(t, v)| {
                let reference: Vec<f32> = v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
                cosine(&model.encode(t.as_str().unwrap()), &reference)
            }).fold(1.0_f32, f32::min);
            println!("worst match with the reference library over {} texts: {worst:.6}", p["texts"].as_array().unwrap().len());
            assert!(worst > 0.999, "{worst}");
        }

        // Where the scores sit, so the floors can be set from data.
        let (mut gold, mut other): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
        let texts: Vec<(&str, Vec<f32>)> = b["memories"].as_array().unwrap().iter().map(|m| (m["id"].as_str().unwrap(), model.encode(&format!("{} {}", m["entities"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect::<Vec<_>>().join(" "), m["content"].as_str().unwrap())))).collect();
        for q in b["questions"].as_array().unwrap() {
            let qv = model.encode(q["q"].as_str().unwrap());
            for (id, v) in &texts {
                (if q["gold"][0] == *id { &mut gold } else { &mut other }).push(cosine(&qv, v));
            }
        }
        let strays: Vec<f32> = b["unrelated"].as_array().unwrap().iter().map(|q| texts.iter().map(|(_, v)| cosine(&model.encode(q.as_str().unwrap()), v)).fold(0.0, f32::max)).collect();
        let (mut gold, mut other, mut strays) = (gold, other, strays);
        for v in [&mut gold, &mut other, &mut strays] {
            v.sort_by(|a, b| a.total_cmp(b));
        }
        println!("question vs its answer     : min {:.2}  p10 {:.2}  median {:.2}", gold[0], at(&gold, 0.1), at(&gold, 0.5));
        println!("question vs other memories : median {:.2}  p90 {:.2}  p99 {:.2}  max {:.2}", at(&other, 0.5), at(&other, 0.9), at(&other, 0.99), other[other.len() - 1]);
        println!("unrelated question, best   : median {:.2}  max {:.2}", at(&strays, 0.5), strays[strays.len() - 1]);

        let model = Embedder::of(model);
        let (hashed, real) = (score(&Embedder::hashed(), &b, now), score(&model, &b, now));
        println!("{:>14} {:>6} {:>6} {:>6} {:>6} {:>10}", "", "@1", "@3", "@5", "MRR", "unrelated answered");
        for (name, s) in [("hashed", hashed), ("local model", real)] {
            println!("{name:>14} {:>6.2} {:>6.2} {:>6.2} {:>6.2} {:>4}/{}", s[0], s[1], s[2], s[3], s[4], s[5]);
        }
        // Where the floors should sit: the meaning floor with the link floor held, then the link floor with the meaning floor held.
        println!("{:>20} {:>6} {:>6} {:>6} {:>6} {:>10}", "meaning / link", "@1", "@3", "@5", "MRR", "unrelated answered");
        let held = STATIC_CUT;
        for (semantic, link) in [(0.15, held.link), (0.18, held.link), (0.2, held.link), (0.22, held.link), (0.25, held.link), (0.3, held.link), (0.35, held.link), (held.semantic, 0.3), (held.semantic, 0.35), (held.semantic, 0.55), (held.semantic, 0.65)] {
            let s = score(&model.clone().with_cut(Cut { semantic, link, ..held }), &b, now);
            println!("{:>13.2} / {:<4.2} {:>6.2} {:>6.2} {:>6.2} {:>6.2} {:>4}/{}", semantic, link, s[0], s[1], s[2], s[3], s[4], s[5]);
        }
        assert!(real[3] > hashed[3] && real[1] >= hashed[1] && real[4] <= hashed[4], "the model must find more without answering more unrelated questions");
    }
}
