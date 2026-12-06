//! Bounded evaluation of vault text using Askama's parser, with no filesystem loader.
use std::collections::BTreeMap;

use crate::clock;
use crate::model::{Collection, Id, Snippet};
use anyhow::{Result, bail, ensure};
use askama_parser::{Ast, Expr, LetValueOrBlock, Node, Syntax, Target, expr::Call, node::Let};

mod fill;
pub use fill::FillSession;
mod lines;
mod plan;
use plan::Insertion;
pub use plan::{Input, RenderPlan};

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
        match self {
            Self::Literal => Ok(body.to_owned()),
            Self::Template(id) => RenderPlan::prepare(data, id, body)?.render(&[]),
        }
    }
}

impl RenderPlan {
    pub fn prepare(data: &Collection, id: Id, body: &str) -> Result<Self> {
        let now = clock::now();
        let mut plan = RenderPlan::default();
        plan.timestamp = clock::timestamp(now);
        let mut expansion = Expansion {
            data,
            plan,
            today: now.date().to_string(),
            path: Vec::new(),
            visits: 0,
            parsed: 0,
        };
        expansion.template(id, body)?;
        Ok(expansion.plan)
    }
}

const BYTE_LIMIT: usize = 4 * 1024 * 1024;
struct Expansion<'a> {
    data: &'a Collection,
    plan: RenderPlan,
    today: String,
    path: Vec<Id>,
    visits: usize,
    parsed: usize,
}

enum Binding {
    Text(String),
    Slot(usize),
}

// String values use ordinary double quotes and JSON escapes. No Rust expressions are evaluated.
fn string(expr: &Expr<'_>) -> Result<String> {
    let Expr::StrLit(s) = expr else {
        bail!("Expected a quoted string")
    };
    ensure!(s.prefix.is_none(), "Expected an unprefixed string");
    if !s.content.contains('\\') {
        return Ok(s.content.into());
    }
    serde_json::from_str(&format!("\"{}\"", s.content))
        .map_err(|_| anyhow::anyhow!("Invalid string escape"))
}

fn input(name: &str, call: &Call<'_>) -> Result<Input> {
    ensure!(
        matches!(&**call.path, Expr::Var("input")) && call.generics.is_none(),
        "Only input(label, required[, default]) is supported"
    );
    ensure!(
        (2..=3).contains(&call.args.len()),
        "Expected input(label, required[, default])"
    );
    let label = string(&call.args[0])?;
    let Expr::BoolLit(required) = &**call.args[1] else {
        bail!("Required must be true or false")
    };
    Ok(Input {
        name: name.into(),
        label,
        required: *required,
        default: call.args.get(2).map(|s| string(s)).transpose()?,
    })
}

impl Expansion<'_> {
    fn bind(&mut self, decl: &Let<'_>, locals: &mut BTreeMap<String, Binding>) -> Result<()> {
        let (Target::Name(name), LetValueOrBlock::Value(value)) = (&decl.var, &decl.val) else {
            bail!("Expected a simple name and value")
        };
        let name = **name;
        ensure!(
            decl.ty.is_none() && !decl.is_mutable,
            "Only immutable untyped names are supported"
        );
        ensure!(
            !matches!(name, "today" | "now") && !locals.contains_key(name),
            "Duplicate or reserved name: {name}"
        );
        let binding = match &***value {
            Expr::Call(call) => Binding::Slot(self.plan.declare(input(name, call)?)?),
            expr => Binding::Text(string(expr)?),
        };
        locals.insert(name.into(), binding);
        Ok(())
    }

    fn variable(
        &mut self,
        id: Id,
        expr: &Expr<'_>,
        locals: &BTreeMap<String, Binding>,
    ) -> Result<()> {
        if let Expr::Call(call) = expr {
            return match &**call.path {
                Expr::Var(name) if call.args.is_empty() && call.generics.is_none() => match *name {
                    "enter" => self.plan.slot(Insertion::Enter),
                    "tab" => self.plan.slot(Insertion::Tab),
                    _ => bail!("Snippet {id}: expected enter() or tab()"),
                },
                _ => bail!("Snippet {id}: expected enter() or tab()"),
            };
        }
        let Expr::Var(name) = expr else {
            bail!("Snippet {id}: expected a simple variable name")
        };
        match *name {
            "now" => {
                let stamp = self.plan.timestamp().to_owned();
                self.plan.append(&stamp)
            }
            "today" => self.plan.append(&self.today),
            name => match locals.get(name) {
                Some(Binding::Slot(i)) => self.plan.slot(Insertion::Answer(*i)),
                Some(Binding::Text(text)) => self.plan.append(text),
                None => {
                    let index = self
                        .plan
                        .inputs()
                        .iter()
                        .position(|i| i.name == name)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Snippet {id}: unknown name {name}; declare it before use"
                            )
                        })?;
                    self.plan.slot(Insertion::Answer(index))
                }
            },
        }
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
        let mut locals = BTreeMap::new();
        let ast = Ast::from_str(body, None, &Syntax::default()).map_err(|e| {
            anyhow::anyhow!("Invalid template in snippet {id} at byte {}", e.offset)
        })?;
        let nodes = ast.nodes();
        for (i, node) in nodes.iter().enumerate() {
            match node.as_ref() {
                Node::Lit(lit) => {
                    let raw = lit
                        .span()
                        .as_infix_of(body)
                        .expect("parsed literal has source span");
                    self.plan.append(lines::literal(body, nodes, i, raw))?;
                }
                Node::Include(i) if i.ws.0.is_none() && i.ws.1.is_none() => {
                    self.include(id, i.path)?
                }
                Node::Expr(ws, expr) if ws.0.is_none() && ws.1.is_none() => {
                    self.variable(id, expr, &locals)?
                }
                Node::Let(d) if d.ws.0.is_none() && d.ws.1.is_none() => {
                    self.bind(d, &mut locals)?
                }
                _ => bail!("Snippet {id}: unsupported template directive or whitespace modifier"),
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
            CopyMode::Literal => self.plan.append(&snippet.body),
        }
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
