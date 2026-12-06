use anyhow::{Result, ensure};

use super::BYTE_LIMIT;

#[derive(Debug, PartialEq)]
pub struct Input {
    pub name: String,
    pub label: String,
    pub required: bool,
    pub default: Option<String>,
}

impl Input {
    pub fn resolve<'a>(&'a self, answer: &'a str) -> Result<&'a str> {
        let value = if answer.is_empty() {
            self.default.as_deref().unwrap_or("")
        } else {
            answer
        };
        ensure!(
            !value.is_empty() || !self.required,
            "{} is required",
            self.name
        );
        Ok(value)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Insertion {
    Answer(usize),
    Enter,
    Tab,
}

/// Only parsed template expressions create insertions; answers are always literal.
#[derive(Debug, Default)]
pub struct RenderPlan {
    text: String,
    slots: Vec<(usize, Insertion)>,
    pub(super) inputs: Vec<Input>,
    pub(super) timestamp: String,
}

impl RenderPlan {
    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }
    pub fn timestamp(&self) -> &str {
        &self.timestamp
    }

    pub(super) fn declare(&mut self, input: Input) -> Result<usize> {
        if let Some(index) = self.inputs.iter().position(|i| i.name == input.name) {
            ensure!(
                self.inputs[index] == input,
                "Conflicting declarations for {}",
                input.name
            );
            return Ok(index);
        }
        ensure!(self.inputs.len() < 128, "Template exceeds 128 inputs");
        self.inputs.push(input);
        Ok(self.inputs.len() - 1)
    }

    pub(super) fn append(&mut self, text: &str) -> Result<()> {
        ensure!(
            text.len() <= BYTE_LIMIT - self.text.len(),
            "Expanded template exceeds 4 MiB"
        );
        self.text.push_str(text);
        Ok(())
    }

    pub(super) fn slot(&mut self, insertion: Insertion) -> Result<()> {
        ensure!(
            self.slots.len() < 65536,
            "Template exceeds 65536 insertions"
        );
        self.slots.push((self.text.len(), insertion));
        Ok(())
    }

    pub fn render(&self, answers: &[String]) -> Result<String> {
        self.render_output(answers, false)
    }

    pub fn render_for_typing(&self, answers: &[String]) -> Result<String> {
        self.render_output(answers, true)
    }

    fn render_output(&self, answers: &[String], typing: bool) -> Result<String> {
        ensure!(
            answers.len() == self.inputs.len(),
            "Template declares inputs; use Fill, copy & save from the snippet list"
        );
        let values = self
            .inputs
            .iter()
            .zip(answers)
            .map(|(i, a)| i.resolve(a))
            .collect::<Result<Vec<_>>>()?;
        let mut size = self.text.len();
        let value = |slot| match slot {
            Insertion::Answer(i) => values[i],
            // The keyboard planner treats CRLF as one Enter, even next to a literal CR or LF.
            Insertion::Enter if typing => "\r\n",
            Insertion::Tab if typing => "\t",
            _ => "",
        };
        for &(_, slot) in &self.slots {
            ensure!(
                value(slot).len() <= BYTE_LIMIT - size,
                "Expanded template exceeds 4 MiB"
            );
            size += value(slot).len();
        }
        let mut result = String::with_capacity(size);
        let mut start = 0;
        for &(end, slot) in &self.slots {
            result.push_str(&self.text[start..end]);
            result.push_str(value(slot));
            start = end;
        }
        result.push_str(&self.text[start..]);
        Ok(result)
    }
}
