//! Values as text within a budget. An array that holds another array twice, as `a = [a, a]`
//! repeated, renders exponentially long text from a small value, so the writer counts bytes and
//! visited values as it goes and stops at the budget.

use super::{Machine, R};
use crate::error::Pos;
use crate::numfmt::number_to_string;
use crate::value::{Class, FuncKind, Val};
use std::rc::Rc;

/// Budget of conversions without a run's limits, as comparisons and property keys: the default
/// `max_string_bytes`.
const DEFAULT_MAX_TEXT: usize = 4 * 1024 * 1024;

const MAX_JOIN_DEPTH: usize = 64;

/// What one conversion may write and visit. Values that write nothing, as empty arrays, still
/// count as visits.
pub(crate) struct TextBudget {
    max_bytes: usize,
    max_visits: usize,
    visits_left: usize,
}

/// The text passed its budget.
pub(crate) struct Exceeded;

impl TextBudget {
    pub(crate) fn new(max_bytes: usize) -> TextBudget {
        let max_visits = max_bytes.max(1024);
        TextBudget {
            max_bytes,
            max_visits,
            visits_left: max_visits,
        }
    }

    fn visits_used(&self) -> usize {
        self.max_visits - self.visits_left
    }
}

/// `v` as text, as `String(v)` gives it. Past the default budget the text is cut short: callers
/// that keep the text use [`Machine::text`], which fails instead.
pub(crate) fn to_string(v: &Val) -> Rc<str> {
    match v {
        Val::Str(s) => s.clone(),
        other => {
            let mut out = String::new();
            let _ = write_text(other, &mut out, &mut TextBudget::new(DEFAULT_MAX_TEXT));
            Rc::from(out)
        }
    }
}

/// Appends `v` as text to `out`. Stops once `out` is longer than the budget.
pub(crate) fn write_text(
    v: &Val,
    out: &mut String,
    budget: &mut TextBudget,
) -> Result<(), Exceeded> {
    write(v, out, &mut Vec::new(), budget)
}

fn write(
    v: &Val,
    out: &mut String,
    seen: &mut Vec<usize>,
    budget: &mut TextBudget,
) -> Result<(), Exceeded> {
    budget.visits_left = budget.visits_left.checked_sub(1).ok_or(Exceeded)?;
    match v {
        Val::Undefined => out.push_str("undefined"),
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Num(n) => out.push_str(&number_to_string(*n)),
        Val::Str(s) => out.push_str(s),
        Val::Arr(a) => {
            let id = Rc::as_ptr(a) as usize;
            if seen.contains(&id) || seen.len() >= MAX_JOIN_DEPTH {
                return Ok(());
            }
            seen.push(id);
            // Writing text runs no script code, so nothing changes the items meanwhile.
            let items = a.items.borrow();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !item.is_nullish() {
                    write(item, out, seen, budget)?;
                }
                if out.len() > budget.max_bytes {
                    return Err(Exceeded);
                }
            }
            seen.pop();
        }
        Val::Obj(o) => match &o.class {
            Class::Plain => out.push_str("[object Object]"),
            Class::Regex(re) => {
                out.push('/');
                out.push_str(re.source());
                out.push('/');
                out.push_str(re.flags());
            }
            Class::Error => {
                let props = o.props.borrow();
                let name = flat_text(props.get("name"), "Error");
                let message = flat_text(props.get("message"), "");
                out.push_str(&name);
                if !message.is_empty() {
                    out.push_str(": ");
                    out.push_str(&message);
                }
            }
        },
        Val::Func(f) => match &f.kind {
            FuncKind::Closure { def, .. } => {
                out.push_str("function ");
                out.push_str(def.name.as_deref().unwrap_or(""));
                out.push_str("() { [code] }");
            }
            _ => out.push_str("function () { [native code] }"),
        },
    }
    if out.len() > budget.max_bytes {
        return Err(Exceeded);
    }
    Ok(())
}

/// Text of an error field without recursing into containers (fields may point back at the error).
pub(crate) fn flat_text(v: Option<&Val>, default: &str) -> String {
    match v {
        None => default.to_string(),
        Some(Val::Arr(_) | Val::Obj(_)) => "[object Object]".to_string(),
        Some(other) => to_string(other).to_string(),
    }
}

impl Machine {
    /// `v` as text. Text built from a value fails with a limit error once it passes
    /// `max_string_bytes`; a string is returned as it is.
    pub(crate) fn text(&mut self, v: &Val, pos: Pos) -> R<Rc<str>> {
        if let Val::Str(s) = v {
            return Ok(s.clone());
        }
        let mut out = String::new();
        let mut budget = TextBudget::new(self.limits.max_string_bytes);
        if write_text(v, &mut out, &mut budget).is_err() {
            return Err(self.limit("string too long", pos));
        }
        self.charge((out.len() / 1024 + budget.visits_used() / 64) as u64, pos)?;
        Ok(Rc::from(out))
    }

    /// The primitive of `v`, as [`super::ops::to_primitive`], within the text limit.
    pub(crate) fn primitive(&mut self, v: &Val, pos: Pos) -> R<Val> {
        match v {
            Val::Arr(_) | Val::Obj(_) | Val::Func(_) => Ok(Val::Str(self.text(v, pos)?)),
            other => Ok(other.clone()),
        }
    }

    /// `v` as a number, within the text limit for arrays and objects.
    pub(crate) fn number(&mut self, v: &Val, pos: Pos) -> R<f64> {
        Ok(super::ops::to_number(&self.primitive(v, pos)?))
    }
}
