use std::fmt;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::json_schema_to_grammar;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::token::data::LlamaTokenData;
use llama_cpp_2::token::data_array::LlamaTokenDataArray;

use crate::local::{Ask, Writer};

const BATCH: usize = 512;
const ANSWER: usize = 1_000;
const CONTEXT: usize = 16_384;
const PATIENCE: Duration = Duration::from_secs(300);

static BACKEND: OnceLock<Option<LlamaBackend>> = OnceLock::new();

#[derive(Debug)]
pub struct LoadError(String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LoadError {}

pub struct Llama {
    backend: &'static LlamaBackend,
    model: LlamaModel,
    threads: i32,
    large: bool,
}

impl Llama {
    pub fn load(model: &Path) -> Result<Self, LoadError> {
        let backend = BACKEND
            .get_or_init(|| {
                let mut backend = LlamaBackend::init().ok()?;
                backend.void_logs();
                Some(backend)
            })
            .as_ref()
            .ok_or_else(|| LoadError("the AI couldn’t be started".into()))?;
        let open = |layers| {
            let params = LlamaModelParams::default().with_n_gpu_layers(layers);
            LlamaModel::load_from_file(backend, model, &params)
        };
        let model = open(999)
            .or_else(|_| open(0))
            .map_err(|error| LoadError(error.to_string()))?;
        let large = model.vocab().tokenize(b"<|turn>", false, true).len() == 1;
        let threads = std::thread::available_parallelism().map_or(4, |count| {
            let count = count.get();
            if count > 4 {
                count / 2
            } else {
                count.saturating_sub(1).max(1)
            }
        });
        Ok(Self {
            backend,
            model,
            threads: threads.min(16) as i32,
            large,
        })
    }

    fn tokens(&self, ask: &Ask) -> Vec<LlamaToken> {
        let vocab = self.model.vocab();
        let mut tokens = Vec::new();
        let mut add = |text: &str, special: bool| {
            tokens.extend(vocab.tokenize(text.as_bytes(), false, special));
        };
        let (open, close) = if self.large {
            ("<bos><|turn>user\n", "<turn|>\n<|turn>model\n")
        } else {
            (
                "<|im_start|>user\n",
                "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n",
            )
        };
        add(open, true);
        add(&ask.instructions, false);
        add("\n\nFILE CONTENT\n", false);
        add(&ask.content, false);
        add("\nEND OF FILE CONTENT\n", false);
        if !ask.notes.is_empty() {
            add(
                "\nNOTES FROM EXEPLAIN'S CHECKER (always correct, use them)\n",
                false,
            );
            add(&ask.notes, false);
        }
        add(close, true);
        tokens
    }
}

impl Writer for Llama {
    fn can_judge(&self) -> bool {
        self.large
    }

    fn write(&self, ask: &Ask) -> Result<String, String> {
        let text = |error: &dyn fmt::Display| error.to_string();
        let started = Instant::now();
        let tokens = self.tokens(ask);
        let size = tokens.len() + ANSWER;
        if size > CONTEXT {
            return Err("this page is too long".into());
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(size as u32))
            .with_n_batch(BATCH as u32)
            .with_n_threads(self.threads)
            .with_n_threads_batch(self.threads);
        let mut context = self
            .model
            .new_context(self.backend, params)
            .map_err(|e| text(&e))?;
        let mut batch = LlamaBatch::new(BATCH, 1);
        for (page, chunk) in tokens.chunks(BATCH).enumerate() {
            batch.clear();
            for (index, token) in chunk.iter().enumerate() {
                let position = page * BATCH + index;
                batch
                    .add(*token, position as i32, &[0], position + 1 == tokens.len())
                    .map_err(|e| text(&e))?;
            }
            context.decode(&mut batch).map_err(|e| text(&e))?;
            in_time(started)?;
        }
        let grammar = json_schema_to_grammar(ask.schema).map_err(|e| text(&e))?;
        let mut grammar =
            LlamaSampler::grammar(&self.model, &tight(&grammar), "root").map_err(|e| text(&e))?;
        let mut out = Vec::new();
        for made in 0..ANSWER {
            in_time(started)?;
            let token = choose(&context, batch.n_tokens() - 1, &mut grammar);
            if self.model.vocab().is_eog(token) {
                return String::from_utf8(out).map_err(|e| text(&e));
            }
            grammar.accept(token);
            out.extend(self.model.vocab().token_to_piece(token, false, None));
            batch.clear();
            batch
                .add(token, (tokens.len() + made) as i32, &[0], true)
                .map_err(|e| text(&e))?;
            context.decode(&mut batch).map_err(|e| text(&e))?;
        }
        Err("the answer was cut off".into())
    }
}

fn in_time(started: Instant) -> Result<(), String> {
    if started.elapsed() > PATIENCE {
        return Err("reading took too long".into());
    }
    Ok(())
}

fn choose(context: &LlamaContext<'_>, at: i32, grammar: &mut LlamaSampler) -> LlamaToken {
    let scores = context.get_logits_ith(at);
    let best = |found: &[LlamaTokenData]| {
        found
            .iter()
            .max_by(|a, b| a.logit().total_cmp(&b.logit()))
            .map(|token| (token.id(), token.logit().is_finite()))
    };
    let all: Vec<_> = scores
        .iter()
        .enumerate()
        .map(|(id, score)| LlamaTokenData::new(LlamaToken(id as i32), *score, 0.0))
        .collect();
    if let Some((token, _)) = best(&all) {
        let first = LlamaTokenData::new(token, 1.0, 0.0);
        let mut first = LlamaTokenDataArray::new(vec![first], false);
        first.apply_sampler(grammar);
        if let Some((token, true)) = best(&first.data) {
            return token;
        }
    }
    let mut all = LlamaTokenDataArray::new(all, false);
    all.apply_sampler(grammar);
    best(&all.data).map_or(LlamaToken(0), |(token, _)| token)
}

fn tight(grammar: &str) -> String {
    grammar
        .lines()
        .map(|line| {
            if line.starts_with("space ::=") {
                "space ::= \" \"?\n".to_owned()
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}
