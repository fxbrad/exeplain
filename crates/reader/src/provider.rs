use async_trait::async_trait;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub about: &'static str,
    pub schema: Value,
}

#[derive(Debug, Clone)]
pub struct Brief {
    pub instructions: String,
    pub tools: Vec<ToolSpec>,
    pub opening: String,
}

#[derive(Debug, Clone)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub id: String,
    pub content: String,
    pub failed: bool,
}

#[derive(Debug, Clone)]
pub enum Input {
    Start,
    Results(Vec<Reply>),
    Say(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Tools,
    Finished,
    Refused,
    CutOff,
}

#[derive(Debug, Clone)]
pub struct Turn {
    pub calls: Vec<Call>,
    pub stop: Stop,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    Key,
    Offline,
    Limit,
    Failed(String),
}

pub trait Provider: Send + Sync {
    fn open(&self, brief: Brief) -> Box<dyn Conversation>;
}

#[async_trait]
pub trait Conversation: Send {
    async fn next(&mut self, input: Input) -> Result<Turn, ProviderError>;
}
