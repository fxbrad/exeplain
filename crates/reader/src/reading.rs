use serde_json::json;

use crate::brief;
use crate::casebook::Casebook;
use crate::limits::Limits;
use crate::provider::{Brief, Call, Input, Provider, ProviderError, Reply, Stop, Turn};
use crate::text;
use crate::tools::{self, Finding, Judgements, Opinion, Submission};
use crate::touch::Touch;

const MAX_CORRECTIONS: usize = 2;
const MAX_NUDGES: usize = 3;
const WRAP_UP_SHARE: f64 = 0.8;

#[derive(Debug, Clone)]
pub struct Checked {
    pub text: String,
    pub touch: Touch,
    pub harmful: bool,
    pub evidence: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub opinion: Opinion,
    pub summary: String,
    pub findings: Vec<Checked>,
    pub unread: Vec<String>,
    pub refused: bool,
}

struct Meter {
    spent: f64,
    limit: f64,
}

impl Meter {
    fn add(&mut self, turn: &Turn) {
        self.spent += turn.cost_usd;
    }

    fn nearly_done(&self) -> bool {
        self.spent >= self.limit * WRAP_UP_SHARE
    }

    fn done(&self) -> bool {
        self.spent >= self.limit
    }
}

enum Ending {
    Submitted(Submission),
    Refused,
    Unfinished,
}

pub async fn read(
    name: &str,
    bytes: Vec<u8>,
    signer: Option<&str>,
    provider: &dyn Provider,
    limits: &Limits,
) -> Result<Outcome, ProviderError> {
    let mut book = Casebook::open(name, bytes, limits.clone());
    let mut meter = Meter {
        spent: 0.0,
        limit: limits.spend_usd,
    };
    let ending = investigate(&mut book, signer, provider, limits, &mut meter).await?;
    let submission = match ending {
        Ending::Submitted(submission) => submission,
        Ending::Refused => {
            return Ok(unfinished(
                &book,
                "The AI declined to read this file.",
                true,
            ));
        }
        Ending::Unfinished => {
            let reason = "It was too long or complicated to finish reading.";
            return Ok(unfinished(&book, reason, false));
        }
    };
    let (proven, dropped) = prove(&book, submission.findings);
    let verdicts = judge(&book, &submission.summary, &proven, provider, &mut meter).await?;
    Ok(settle(
        &book,
        submission.opinion,
        &submission.summary,
        submission.could_not_read,
        proven,
        dropped,
        verdicts,
    ))
}

async fn investigate(
    book: &mut Casebook,
    signer: Option<&str>,
    provider: &dyn Provider,
    limits: &Limits,
    meter: &mut Meter,
) -> Result<Ending, ProviderError> {
    let opening = json!({
        "publisher_confirmed_by_windows": signer.map(|name| text::plain(name, 120)),
        "untrusted_file_content": book.list(0),
    });
    let mut talk = provider.open(Brief {
        instructions: brief::READING.to_owned(),
        tools: tools::for_reading(),
        opening: format!("Read this file and submit your answer.\n{opening}"),
    });
    let mut input = Input::Start;
    let mut corrections = 0;
    let mut nudges = 0;
    let mut wrapped_up = false;
    for _ in 0..limits.turns {
        let turn = talk.next(input).await?;
        meter.add(&turn);
        match turn.stop {
            Stop::Refused => return Ok(Ending::Refused),
            Stop::CutOff => return Ok(Ending::Unfinished),
            Stop::Finished => {
                nudges += 1;
                if nudges > MAX_NUDGES || meter.done() {
                    return Ok(Ending::Unfinished);
                }
                input = Input::Say(brief::NUDGE.to_owned());
                continue;
            }
            Stop::Tools => {}
        }
        let mut replies = Vec::new();
        for call in &turn.calls {
            if call.name != tools::SUBMIT {
                replies.push(tools::run(book, call));
                continue;
            }
            match tools::input::<Submission>(call) {
                Ok(submission) => {
                    let problems = problems(book, &submission);
                    let last = corrections >= MAX_CORRECTIONS || meter.nearly_done();
                    if problems.is_empty() || last {
                        return Ok(Ending::Submitted(submission));
                    }
                    corrections += 1;
                    replies.push(refuse(
                        call,
                        json!({ "fix_these_then_submit_again": problems }),
                    ));
                }
                Err(message) => replies.push(refuse(call, json!({ "problem": message }))),
            }
        }
        if meter.done() {
            return Ok(Ending::Unfinished);
        }
        if meter.nearly_done()
            && !wrapped_up
            && let Some(last) = replies.last_mut()
        {
            wrapped_up = true;
            last.content = format!("{}\n{}", last.content, brief::WRAP_UP);
        }
        input = Input::Results(replies);
    }
    Ok(Ending::Unfinished)
}

fn refuse(call: &Call, content: serde_json::Value) -> Reply {
    Reply {
        id: call.id.clone(),
        content: content.to_string(),
        failed: true,
    }
}

fn problems(book: &Casebook, submission: &Submission) -> Vec<String> {
    let mut out = Vec::new();
    for (number, finding) in submission.findings.iter().enumerate() {
        if finding.evidence.is_empty() {
            out.push(format!("finding {} has no evidence", number + 1));
        }
        for proof in &finding.evidence {
            if !book.proves(&proof.part, &proof.place, &proof.quote) {
                out.push(format!(
                    "finding {}: the quote is not at the place given",
                    number + 1
                ));
            }
        }
    }
    if submission.opinion == Opinion::Dangerous && !submission.findings.iter().any(|f| f.harmful) {
        out.push("dangerous needs at least one harmful finding".into());
    }
    if submission.opinion == Opinion::Safe {
        let left = book.outstanding();
        out.extend(
            left.iter()
                .take(30)
                .map(|(part, what)| format!("{part}: {what}")),
        );
    }
    out
}

pub fn prove(book: &Casebook, findings: Vec<Finding>) -> (Vec<Finding>, bool) {
    let before = findings.len();
    let kept: Vec<_> = findings
        .into_iter()
        .filter(|finding| {
            !finding.evidence.is_empty()
                && finding
                    .evidence
                    .iter()
                    .all(|proof| book.proves(&proof.part, &proof.place, &proof.quote))
        })
        .collect();
    let dropped = kept.len() < before;
    (kept, dropped)
}

async fn judge(
    book: &Casebook,
    summary: &str,
    findings: &[Finding],
    provider: &dyn Provider,
    meter: &mut Meter,
) -> Result<Option<Vec<bool>>, ProviderError> {
    if findings.is_empty() {
        return Ok(Some(vec![false]));
    }
    let mut claims = vec![json!({ "claim": 0, "text": summary })];
    for (number, finding) in findings.iter().enumerate() {
        let shown = finding.evidence.iter().take(6).map(|proof| {
            json!({
                "quote": proof.quote,
                "untrusted_file_content": book.surroundings(&proof.part, &proof.place),
            })
        });
        claims.push(json!({
            "claim": number + 1,
            "text": finding.text,
            "said_to_be_harmful": finding.harmful,
            "evidence": shown.collect::<Vec<_>>(),
        }));
    }
    let mut talk = provider.open(Brief {
        instructions: brief::JUDGING.to_owned(),
        tools: tools::for_judging(),
        opening: json!({ "claims": claims }).to_string(),
    });
    let mut input = Input::Start;
    for _ in 0..2 {
        let turn = talk.next(input).await?;
        meter.add(&turn);
        if matches!(turn.stop, Stop::Refused | Stop::CutOff) {
            return Ok(None);
        }
        let answer = turn
            .calls
            .iter()
            .find(|call| call.name == tools::JUDGE)
            .map(|call| (call, tools::input::<Judgements>(call)));
        input = match answer {
            Some((_, Ok(judgements))) => {
                let mut out = vec![false; findings.len() + 1];
                for result in judgements.results {
                    if let Some(slot) = out.get_mut(result.claim) {
                        *slot = result.supported;
                    }
                }
                return Ok(Some(out));
            }
            Some((call, Err(message))) => {
                Input::Results(vec![refuse(call, json!({ "problem": message }))])
            }
            None => Input::Say(brief::JUDGE_NUDGE.to_owned()),
        };
    }
    Ok(None)
}

pub fn settle(
    book: &Casebook,
    wanted: Opinion,
    summary: &str,
    could_not_read: Vec<String>,
    proven: Vec<Finding>,
    dropped: bool,
    verdicts: Option<Vec<bool>>,
) -> Outcome {
    let mut unread = book.gap_sentences();
    let judged = verdicts.is_some();
    let verdicts = verdicts.unwrap_or_else(|| vec![false; proven.len() + 1]);
    let supported = |index: usize| verdicts.get(index).copied().unwrap_or(false);
    let rejected = (1..=proven.len()).any(|index| !supported(index));
    let findings: Vec<Checked> = proven
        .into_iter()
        .enumerate()
        .filter(|(index, _)| supported(index + 1))
        .map(|(_, finding)| Checked {
            text: text::plain(&finding.text, 240),
            touch: finding.touch,
            harmful: finding.harmful,
            evidence: finding
                .evidence
                .iter()
                .map(|proof| {
                    (
                        book.place_label(&proof.part, &proof.place),
                        text::plain(&proof.quote, 240),
                    )
                })
                .collect(),
        })
        .collect();
    for sentence in could_not_read.iter().take(8) {
        let sentence = text::plain(sentence, 200);
        if !sentence.is_empty() && !unread.contains(&sentence) {
            unread.push(sentence);
        }
    }
    if !judged {
        unread.push("The second check couldn’t be finished.".to_owned());
    } else if dropped || rejected {
        unread.push(
            "Some of what the AI said couldn’t be matched to the file, so it was left out."
                .to_owned(),
        );
    }
    if book.aimed_at_reader {
        unread.push("It contains text written to mislead AI checkers.".to_owned());
    }
    let harmful = findings.iter().find(|finding| finding.harmful);
    let opinion = match wanted {
        Opinion::Dangerous if harmful.is_some() => Opinion::Dangerous,
        Opinion::Safe
            if harmful.is_none()
                && !findings.is_empty()
                && unread.is_empty()
                && supported(0)
                && book.outstanding().is_empty() =>
        {
            Opinion::Safe
        }
        _ => Opinion::Unsure,
    };
    if opinion == Opinion::Unsure && wanted == Opinion::Safe && unread.is_empty() {
        unread.push("Not all of it was read closely enough to be sure.".to_owned());
    }
    let summary = match (opinion, harmful) {
        (Opinion::Dangerous, Some(finding)) if !supported(0) => finding.text.clone(),
        (Opinion::Unsure, _) if wanted != Opinion::Unsure || !supported(0) => {
            "Exeplain couldn’t read enough of this file to be sure what it does.".to_owned()
        }
        _ => text::plain(summary, 280),
    };
    Outcome {
        opinion,
        summary,
        findings,
        unread,
        refused: false,
    }
}

fn unfinished(book: &Casebook, reason: &str, refused: bool) -> Outcome {
    let mut unread = vec![reason.to_owned()];
    unread.extend(book.gap_sentences());
    Outcome {
        opinion: Opinion::Unsure,
        summary: "Exeplain couldn’t read enough of this file to be sure what it does.".to_owned(),
        findings: Vec::new(),
        unread,
        refused,
    }
}
