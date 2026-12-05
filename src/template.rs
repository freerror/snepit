//! Copy-time expansion. Askama's derive compiles files at build time; vault bodies
//! instead use its parser and a small runtime evaluator with no filesystem loader.
use crate::model::{Collection, Id, Snippet};
use anyhow::{Result, bail, ensure};
use askama_parser::{Ast, Node, Syntax};

/// Use the displayed version's expansion setting and body, even in a historical preview.
#[derive(Clone, Copy, Default)]
pub enum CopyMode {
    #[default]
    Literal,
    Template(Id),
}

impl CopyMode {
    pub fn for_snippet(id: Id, snippet: &Snippet) -> Self {
        if snippet.expand_on_copy {
            Self::Template(id)
        } else {
            Self::Literal
        }
    }

    pub fn render(self, data: &Collection, body: &str) -> Result<String> {
        let Self::Template(id) = self else {
            return Ok(body.to_owned());
        };
        let mut expansion = Expansion {
            data,
            output: String::new(),
            path: Vec::new(),
            visits: 0,
            parsed: 0,
        };
        expansion.template(id, body)?;
        Ok(expansion.output)
    }
}

const BYTE_LIMIT: usize = 4 * 1024 * 1024;
struct Expansion<'a> {
    data: &'a Collection,
    output: String,
    path: Vec<Id>,
    visits: usize,
    parsed: usize,
}

impl Expansion<'_> {
    fn append(&mut self, text: &str) -> Result<()> {
        ensure!(
            text.len() <= BYTE_LIMIT - self.output.len(),
            "Expanded template exceeds 4 MiB"
        );
        self.output.push_str(text);
        Ok(())
    }

    fn template(&mut self, id: Id, body: &str) -> Result<()> {
        ensure!(
            !self.path.contains(&id),
            "Circular template reference to snippet {id}"
        );
        ensure!(self.path.len() < 32, "Template nesting exceeds 32 snippets");
        ensure!(
            body.len() <= BYTE_LIMIT - self.parsed,
            "Template source exceeds 4 MiB"
        );
        self.parsed += body.len();
        self.path.push(id);
        let ast = Ast::from_str(body, None, &Syntax::default()).map_err(|e| {
            anyhow::anyhow!("Invalid template in snippet {id} at byte {}", e.offset)
        })?;
        for node in ast.nodes() {
            match node.as_ref() {
                Node::Lit(lit) => {
                    self.append(&lit.lws)?;
                    self.append(&lit.val)?;
                    self.append(&lit.rws)?;
                }
                Node::Include(inc) if inc.ws.0.is_none() && inc.ws.1.is_none() => {
                    self.include(id, inc.path)?;
                }
                _ => bail!(
                    "Snippet {id}: only literal text and {{% include \"ID\" %}} are supported"
                ),
            }
        }
        self.path.pop();
        Ok(())
    }

    fn include(&mut self, parent: Id, reference: &str) -> Result<()> {
        self.visits += 1;
        ensure!(self.visits <= 1024, "Template exceeds 1024 includes");
        let id: Id = reference
            .parse()
            .ok()
            .filter(|_| reference.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| {
                anyhow::anyhow!("Snippet {parent}: include requires a quoted decimal snippet ID")
            })?;
        let snippet =
            self.data.snippets.get(&id).ok_or_else(|| {
                anyhow::anyhow!("Snippet {parent} references missing snippet {id}")
            })?;
        match CopyMode::for_snippet(id, snippet) {
            CopyMode::Template(_) => self.template(id, &snippet.body),
            CopyMode::Literal => self.append(&snippet.body),
        }
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
