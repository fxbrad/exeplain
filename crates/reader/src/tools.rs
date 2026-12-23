use schemars::{JsonSchema, generate::SchemaSettings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::casebook::Casebook;
use crate::decode::Method;
use crate::provider::{Call, Reply, ToolSpec};
use crate::touch::Touch;

pub const SUBMIT: &str = "submit";
pub const JUDGE: &str = "judge";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListInput {
    from: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PartInput {
    part: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RangeInput {
    part: String,
    from: usize,
    count: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchInput {
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CodeInput {
    part: String,
    address: String,
    count: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UsesInput {
    part: String,
    place: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DecodeInput {
    part: String,
    place: String,
    quote: String,
    method: Method,
    key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Opinion {
    Safe,
    Dangerous,
    Unsure,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub part: String,
    pub place: String,
    pub quote: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub text: String,
    pub touch: Touch,
    pub harmful: bool,
    pub evidence: Vec<Proof>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub opinion: Opinion,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub could_not_read: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Judgement {
    pub claim: usize,
    pub supported: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Judgements {
    pub results: Vec<Judgement>,
}

pub fn for_reading() -> Vec<ToolSpec> {
    vec![
        spec::<ListInput>(
            "list_parts",
            "List the file and everything unpacked from it, starting at an index.",
        ),
        spec::<PartInput>(
            "overview",
            "Describe one part. For a program this gives sections, imports, exports and the entry address.",
        ),
        spec::<RangeInput>(
            "read_lines",
            "Read lines of a script or text part. Lines count from 1. Up to 600 at a time.",
        ),
        spec::<RangeInput>(
            "strings",
            "Read the text found inside a program or data part, from an index. Up to 400 at a time.",
        ),
        spec::<SearchInput>(
            "search",
            "Find text in the lines, strings and imports of every part.",
        ),
        spec::<CodeInput>(
            "code",
            "Turn program code at an address into instructions. Up to 300 at a time.",
        ),
        spec::<UsesInput>(
            "uses",
            "Find the code that uses an import, string or code place in a program.",
        ),
        spec::<DecodeInput>(
            "decode",
            "Undo one layer of encoding and add the result as a new part. Put the exact encoded text in quote, or leave quote empty to take the whole place. Use place \"all\" for the whole part. key is only for xor: plain text, or hex starting with 0x.",
        ),
        spec::<Submission>(
            SUBMIT,
            "Give the final answer. Call this once, when the reading is finished.",
        ),
    ]
}

pub fn for_judging() -> Vec<ToolSpec> {
    vec![spec::<Judgements>(
        JUDGE,
        "Give one result for every claim.",
    )]
}

fn spec<T: JsonSchema>(name: &'static str, about: &'static str) -> ToolSpec {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut schema = schema.to_value();
    tidy(&mut schema);
    ToolSpec {
        name,
        about,
        schema,
    }
}

fn tidy(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for key in ["title", "format", "minimum"] {
                if map.get(key).is_some_and(|v| !v.is_object()) {
                    map.remove(key);
                }
            }
            map.values_mut().for_each(tidy);
        }
        Value::Array(items) => items.iter_mut().for_each(tidy),
        _ => {}
    }
}

pub fn run(book: &mut Casebook, call: &Call) -> Reply {
    let result = dispatch(book, call);
    let failed = result.is_err();
    let content = match result {
        Ok(value) => json!({ "untrusted_file_content": value }),
        Err(message) => json!({ "problem": message }),
    };
    Reply {
        id: call.id.clone(),
        content: content.to_string(),
        failed,
    }
}

fn dispatch(book: &mut Casebook, call: &Call) -> Result<Value, String> {
    match call.name.as_str() {
        "list_parts" => Ok(book.list(input::<ListInput>(call)?.from)),
        "overview" => book.overview(&input::<PartInput>(call)?.part),
        "read_lines" => {
            let range: RangeInput = input(call)?;
            book.read(&range.part, range.from, range.count)
        }
        "strings" => {
            let range: RangeInput = input(call)?;
            book.strings(&range.part, range.from, range.count)
        }
        "search" => book.search(&input::<SearchInput>(call)?.text),
        "code" => {
            let code: CodeInput = input(call)?;
            book.code(&code.part, &code.address, code.count)
        }
        "uses" => {
            let uses: UsesInput = input(call)?;
            book.uses(&uses.part, &uses.place)
        }
        "decode" => {
            let ask: DecodeInput = input(call)?;
            book.decode(&ask.part, &ask.place, &ask.quote, ask.method, &ask.key)
        }
        _ => Err("there is no such tool".into()),
    }
}

pub fn input<T: DeserializeOwned>(call: &Call) -> Result<T, String> {
    serde_json::from_value(call.input.clone()).map_err(|e| e.to_string())
}
