use anthropic::types::beta::messages::{
    BetaCacheControl, BetaContentBlock, BetaEffortLevel, BetaFallbacksParam, BetaMessage,
    BetaMessageParam, BetaOutputConfig, BetaStopReason, BetaTool, BetaToolInputSchema,
    BetaToolResultBlockParam, MessageCreateParams,
};
use anthropic::{ApiErrorKind, CallError, Client};
use async_trait::async_trait;

use crate::provider::{Brief, Call, Conversation, Input, Provider, ProviderError, Stop, Turn};

const FALLBACK: &str = "server-side-fallback-2026-07-01";
const MAX_TOKENS: i64 = 20_000;

#[derive(Debug, Clone)]
pub struct Model {
    pub name: String,
    pub input_usd: f64,
    pub cached_usd: f64,
    pub written_usd: f64,
    pub output_usd: f64,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            name: "claude-opus-5-6".to_owned(),
            input_usd: 4.0,
            cached_usd: 0.2,
            written_usd: 5.0,
            output_usd: 20.0,
        }
    }
}

pub struct Anthropic {
    client: Client,
    model: Model,
}

impl Anthropic {
    pub fn new(key: &str, model: Model) -> Option<Self> {
        Some(Self::with_client(Client::new(key).ok()?, model))
    }

    pub fn with_client(client: Client, model: Model) -> Self {
        Self { client, model }
    }
}

impl Provider for Anthropic {
    fn open(&self, brief: Brief) -> Box<dyn Conversation> {
        let mut params = MessageCreateParams::new(
            self.model.name.as_str(),
            [BetaMessageParam::user(brief.opening)],
            MAX_TOKENS,
        )
        .add_beta(FALLBACK)
        .fallbacks(BetaFallbacksParam::Default)
        .system(brief.instructions)
        .cache_control(BetaCacheControl::ephemeral())
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::High));
        let mut broken = None;
        for tool in brief.tools {
            match BetaToolInputSchema::try_from(tool.schema) {
                Ok(schema) => {
                    params = params.add_tool(
                        BetaTool::new(tool.name, schema)
                            .description(tool.about)
                            .strict(true),
                    );
                }
                Err(error) => broken = Some(error.to_string()),
            }
        }
        Box::new(Talk {
            client: self.client.clone(),
            model: self.model.clone(),
            params,
            broken,
        })
    }
}

struct Talk {
    client: Client,
    model: Model,
    params: MessageCreateParams,
    broken: Option<String>,
}

#[async_trait]
impl Conversation for Talk {
    async fn next(&mut self, input: Input) -> Result<Turn, ProviderError> {
        if let Some(reason) = &self.broken {
            return Err(ProviderError::Failed(reason.clone()));
        }
        let message = match input {
            Input::Start => None,
            Input::Say(text) => Some(BetaMessageParam::user(text)),
            Input::Results(replies) => {
                let blocks: Vec<_> = replies
                    .into_iter()
                    .map(|reply| {
                        BetaToolResultBlockParam::new(reply.id)
                            .content(reply.content)
                            .is_error(reply.failed)
                    })
                    .collect();
                Some(BetaMessageParam::user(blocks))
            }
        };
        if let Some(message) = message {
            self.params = self.params.clone().add_message(message);
        }
        let mut cost_usd = 0.0;
        for attempt in 0..2 {
            let reply = self
                .client
                .beta()
                .messages()
                .create(&self.params)
                .await
                .map_err(explain)?;
            cost_usd += self.cost(&reply);
            let stop = match &reply.stop_reason {
                Some(BetaStopReason::ToolUse) => Stop::Tools,
                Some(BetaStopReason::EndTurn) => Stop::Finished,
                Some(BetaStopReason::Refusal) => Stop::Refused,
                Some(BetaStopReason::SchemaEnforcementFailed) if attempt == 0 => continue,
                _ => Stop::CutOff,
            };
            let calls = match stop {
                Stop::Tools => reply
                    .tool_uses()
                    .map(|call| {
                        Ok(Call {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            input: call
                                .parse_input()
                                .map_err(|error| ProviderError::Failed(error.to_string()))?,
                        })
                    })
                    .collect::<Result<Vec<_>, ProviderError>>()?,
                _ => Vec::new(),
            };
            if matches!(stop, Stop::Tools | Stop::Finished) {
                self.keep(reply);
            }
            return Ok(Turn {
                calls,
                stop,
                cost_usd,
            });
        }
        Ok(Turn {
            calls: Vec::new(),
            stop: Stop::CutOff,
            cost_usd,
        })
    }
}

impl Talk {
    fn cost(&self, reply: &BetaMessage) -> f64 {
        let usage = &reply.usage;
        let cached = usage.cache_read_input_tokens.unwrap_or(0) as f64;
        let written = usage.cache_creation_input_tokens.unwrap_or(0) as f64;
        let total = usage.input_tokens as f64 * self.model.input_usd
            + cached * self.model.cached_usd
            + written * self.model.written_usd
            + usage.output_tokens as f64 * self.model.output_usd;
        total / 1_000_000.0
    }

    fn keep(&mut self, mut reply: BetaMessage) {
        let boundary = reply
            .content
            .iter()
            .rposition(|block| block.kind() == "fallback")
            .unwrap_or(0);
        let mut index = 0;
        reply.content.retain(|block| {
            let before = index < boundary;
            index += 1;
            match block {
                BetaContentBlock::Text(text) => !text.text.is_empty(),
                _ => !before || block.kind() == "fallback",
            }
        });
        if !reply.content.is_empty() {
            self.params = self.params.clone().add_message(reply);
        }
    }
}

fn explain(error: CallError) -> ProviderError {
    match error {
        CallError::Api(error) => match error.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => ProviderError::Key,
            ApiErrorKind::PaymentRequired | ApiErrorKind::RateLimit => ProviderError::Limit,
            kind => ProviderError::Failed(format!("{kind:?}")),
        },
        CallError::Connection(_) | CallError::Timeout(_) => ProviderError::Offline,
        error => ProviderError::Failed(error.to_string()),
    }
}
