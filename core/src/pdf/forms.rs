use super::write::{TextBox, overlays};
use super::{Pdf, refuse};
use crate::tool::ToolError;
use lopdf::{Dictionary, Object, ObjectId, decode_text_string, dictionary, text_string};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

const MAX_DEPTH: usize = 32;
const READ_ONLY: i64 = 1;
const MULTILINE: i64 = 1 << 12;
const HIDDEN_TEXT: i64 = 1 << 13;
const RADIO: i64 = 1 << 15;
const PUSH_BUTTON: i64 = 1 << 16;
const EDITABLE_LIST: i64 = 1 << 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Text,
    Lines,
    Check,
    Choice,
    Other,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub value: String,
    pub options: Vec<String>,
    pub locked: bool,
    #[serde(skip)]
    id: ObjectId,
    #[serde(skip)]
    widgets: Vec<ObjectId>,
    #[serde(skip)]
    flags: i64,
    #[serde(skip)]
    limit: Option<usize>,
    #[serde(skip)]
    look: String,
}

#[derive(Clone, Default)]
struct Above {
    name: String,
    kind: Vec<u8>,
    flags: i64,
    value: Option<Object>,
    look: String,
}

impl Pdf {
    pub(super) fn questions(&self) -> Vec<Question> {
        let Some(form) = self.form() else {
            return Vec::new();
        };
        let above = Above {
            look: self.string(&form, b"DA"),
            ..Above::default()
        };
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(fields) = form.get(b"Fields") {
            for field in self.array(fields) {
                self.walk(&field, &above, 0, &mut seen, &mut found);
            }
        }
        found
    }

    fn string(&self, entries: &Dictionary, key: &[u8]) -> String {
        entries
            .get(key)
            .ok()
            .and_then(|value| decode_text_string(&self.resolve(value)).ok())
            .unwrap_or_default()
    }

    fn walk(
        &self,
        field: &Object,
        above: &Above,
        depth: usize,
        seen: &mut HashSet<ObjectId>,
        found: &mut Vec<Question>,
    ) {
        let Ok(id) = field.as_reference() else {
            return;
        };
        if depth > MAX_DEPTH || !seen.insert(id) {
            return;
        }
        let entries = self.dictionary(field);
        let mut own = above.clone();
        let part = self.string(&entries, b"T");
        if !part.is_empty() {
            own.name = if above.name.is_empty() {
                part
            } else {
                format!("{}.{part}", above.name)
            };
        }
        if let Ok(kind) = entries.get(b"FT").and_then(Object::as_name) {
            own.kind = kind.to_vec();
        }
        if let Ok(flags) = entries.get(b"Ff").and_then(Object::as_i64) {
            own.flags = flags;
        }
        if let Ok(value) = entries.get(b"V") {
            own.value = Some(self.resolve(value));
        }
        let look = self.string(&entries, b"DA");
        if !look.is_empty() {
            own.look = look;
        }
        let kids = entries.get(b"Kids").map(|kids| self.array(kids));
        let kids = kids.unwrap_or_default();
        let named = |kid: &Object| self.dictionary(kid).has(b"T");
        if kids.iter().any(named) {
            for kid in &kids {
                self.walk(kid, &own, depth + 1, seen, found);
            }
            return;
        }
        let widgets: Vec<ObjectId> = if kids.is_empty() {
            vec![id]
        } else {
            kids.iter()
                .filter_map(|kid| kid.as_reference().ok())
                .collect()
        };
        let label = self.string(&entries, b"TU");
        found.push(self.question(id, &entries, own, widgets, label));
    }

    fn question(
        &self,
        id: ObjectId,
        entries: &Dictionary,
        own: Above,
        widgets: Vec<ObjectId>,
        label: String,
    ) -> Question {
        let states = self.states(&widgets);
        let kind = match own.kind.as_slice() {
            b"Tx" if own.flags & MULTILINE != 0 => Kind::Lines,
            b"Tx" => Kind::Text,
            b"Ch" => Kind::Choice,
            b"Btn" if own.flags & PUSH_BUTTON != 0 => Kind::Other,
            b"Btn" if own.flags & RADIO != 0 || states.len() > 1 => Kind::Choice,
            b"Btn" => Kind::Check,
            _ => Kind::Other,
        };
        let options = match (kind, own.kind.as_slice()) {
            (Kind::Choice, b"Ch") => self
                .choices(entries)
                .into_iter()
                .map(|(_, shown)| shown)
                .collect(),
            (Kind::Choice, _) => states.clone(),
            _ => Vec::new(),
        };
        let value = match &own.value {
            Some(Object::Name(name)) => {
                let name = String::from_utf8_lossy(name).into_owned();
                match kind {
                    Kind::Check if name != "Off" => "yes".into(),
                    Kind::Choice if name != "Off" => name,
                    _ => String::new(),
                }
            }
            Some(value) => {
                let text = decode_text_string(value).unwrap_or_default();
                self.choices(entries)
                    .into_iter()
                    .find(|(stored, _)| *stored == text)
                    .map_or(text, |(_, shown)| shown)
            }
            None => String::new(),
        };
        let limit = entries
            .get(b"MaxLen")
            .and_then(Object::as_i64)
            .ok()
            .and_then(|limit| usize::try_from(limit).ok());
        Question {
            label: if label.is_empty() {
                own.name.clone()
            } else {
                label
            },
            name: own.name,
            kind,
            value,
            options,
            locked: own.flags & READ_ONLY != 0 || kind == Kind::Other,
            id,
            widgets,
            flags: own.flags,
            limit,
            look: own.look,
        }
    }

    fn choices(&self, entries: &Dictionary) -> Vec<(String, String)> {
        let Ok(options) = entries.get(b"Opt") else {
            return Vec::new();
        };
        let text = |value: &Object| decode_text_string(&self.resolve(value)).unwrap_or_default();
        self.array(options)
            .iter()
            .map(|option| match self.array(option)[..] {
                [ref stored, ref shown] => (text(stored), text(shown)),
                _ => (text(option), text(option)),
            })
            .collect()
    }

    fn states(&self, widgets: &[ObjectId]) -> Vec<String> {
        let mut states: Vec<String> = Vec::new();
        for state in widgets.iter().filter_map(|id| self.state(*id)) {
            if !states.contains(&state) {
                states.push(state);
            }
        }
        states
    }

    fn state(&self, widget: ObjectId) -> Option<String> {
        let entries = self.document.get_dictionary(widget).ok()?;
        let looks = self.dictionary(entries.get(b"AP").ok()?);
        let normal = self.dictionary(looks.get(b"N").ok()?);
        normal
            .iter()
            .map(|(name, _)| String::from_utf8_lossy(name).into_owned())
            .find(|name| name != "Off")
    }

    pub(super) fn fill(&mut self, values: &BTreeMap<String, String>) -> Result<(), ToolError> {
        let questions = self.questions();
        if questions.is_empty() {
            return Err(refuse("This PDF has no form that can be filled in"));
        }
        let mut boxes = Vec::new();
        for (name, value) in values {
            let question = questions
                .iter()
                .find(|question| question.name == *name)
                .ok_or_else(|| refuse(format!("The form has no field called {name}")))?;
            if question.value == *value {
                continue;
            }
            if question.locked {
                return Err(refuse(format!("{} cannot be filled in", question.label)));
            }
            match question.kind {
                Kind::Text | Kind::Lines => {
                    if question
                        .limit
                        .is_some_and(|limit| value.chars().count() > limit)
                    {
                        return Err(refuse(format!(
                            "The text for {} is too long",
                            question.label
                        )));
                    }
                    self.set_value(question.id, text_string(value))?;
                    boxes.extend(self.boxes(question, value));
                }
                Kind::Choice if self.states(&question.widgets).is_empty() => {
                    let entries = self.dictionary(&question.id.into());
                    let options = self.choices(&entries);
                    let stored = options
                        .into_iter()
                        .find(|(_, shown)| shown == value)
                        .map(|(stored, _)| stored)
                        .or_else(|| {
                            let free = value.is_empty() || question.flags & EDITABLE_LIST != 0;
                            free.then(|| value.clone())
                        })
                        .ok_or_else(|| {
                            refuse(format!("{value} is not a choice for {}", question.label))
                        })?;
                    self.set_value(question.id, text_string(&stored))?;
                    self.page_mut(question.id)?.remove(b"I");
                    boxes.extend(self.boxes(question, value));
                }
                Kind::Check | Kind::Choice => {
                    let states = self.states(&question.widgets);
                    let state = if question.kind == Kind::Check {
                        let on = states.first().cloned().unwrap_or_else(|| "Yes".into());
                        if value.is_empty() { "Off".into() } else { on }
                    } else if value.is_empty() {
                        "Off".into()
                    } else if states.contains(value) {
                        value.clone()
                    } else {
                        return Err(refuse(format!(
                            "{value} is not a choice for {}",
                            question.label
                        )));
                    };
                    self.set_value(question.id, Object::Name(state.clone().into_bytes()))?;
                    for widget in &question.widgets {
                        let shown = if self.state(*widget).as_ref() == Some(&state) {
                            state.clone()
                        } else {
                            "Off".into()
                        };
                        self.page_mut(*widget)?
                            .set("AS", Object::Name(shown.into_bytes()));
                    }
                }
                Kind::Other => {}
            }
        }
        self.draw(boxes)?;
        if let Some(mut form) = self.form() {
            form.remove(b"XFA");
            form.remove(b"NeedAppearances");
            self.set_form(form);
        }
        Ok(())
    }

    fn set_value(&mut self, id: ObjectId, value: Object) -> Result<(), ToolError> {
        let entries = self.page_mut(id)?;
        entries.set("V", value);
        entries.remove(b"RV");
        Ok(())
    }

    fn boxes(&self, question: &Question, value: &str) -> Vec<(ObjectId, TextBox)> {
        let parts: Vec<&str> = question.look.split_whitespace().collect();
        let size = parts
            .iter()
            .position(|part| *part == "Tf")
            .and_then(|place| parts.get(place.checked_sub(1)?)?.parse().ok())
            .unwrap_or(0.0);
        let text = if question.flags & HIDDEN_TEXT != 0 && question.kind == Kind::Text {
            "*".repeat(value.chars().count())
        } else {
            value.into()
        };
        question
            .widgets
            .iter()
            .filter_map(|id| {
                let entries = self.document.get_dictionary(*id).ok()?;
                let [left, bottom, right, top] = self.rectangle(entries.get(b"Rect").ok()?)?;
                let side = entries.get(b"Q").and_then(Object::as_i64).unwrap_or(0);
                let look = TextBox {
                    text: text.clone(),
                    width: right - left,
                    height: top - bottom,
                    size,
                    side,
                    many: question.kind == Kind::Lines,
                };
                Some((*id, look))
            })
            .collect()
    }

    fn draw(&mut self, boxes: Vec<(ObjectId, TextBox)>) -> Result<(), ToolError> {
        if boxes.is_empty() {
            return Ok(());
        }
        let sizes: Vec<(f32, f32)> = boxes
            .iter()
            .map(|(_, area)| (area.width.max(3.0), area.height.max(3.0)))
            .collect();
        let mut fonts = super::write::Fonts::new("");
        let bytes = overlays(&sizes, &mut |surface, index, _, _| {
            boxes[index].1.draw(surface, &mut fonts)
        })?;
        for ((widget, _), mut form) in boxes.iter().zip(self.import(&bytes)?) {
            let mut content = b"/Tx BMC\n".to_vec();
            content.extend(&form.content);
            content.extend(b"\nEMC\n");
            form.set_plain_content(content);
            let form = self.document.add_object(form);
            self.page_mut(*widget)?
                .set("AP", dictionary! { "N" => form });
        }
        Ok(())
    }
}
