use super::{Pdf, failed, refuse};
use crate::tool::ToolError;
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream, decode_text_string, dictionary, text_string,
};
use std::collections::HashSet;

const MAX_DEPTH: usize = 64;
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
const LETTER: [f32; 4] = [0.0, 0.0, 612.0, 792.0];

fn scrub(object: &mut Object, gone: &HashSet<ObjectId>) {
    match object {
        Object::Reference(id) if gone.contains(id) => *object = Object::Null,
        Object::Array(items) => {
            for item in items {
                scrub(item, gone);
            }
        }
        Object::Dictionary(entries) => scrub_entries(entries, gone),
        Object::Stream(stream) => scrub_entries(&mut stream.dict, gone),
        _ => {}
    }
}

fn scrub_entries(entries: &mut Dictionary, gone: &HashSet<ObjectId>) {
    for (_, value) in entries.iter_mut() {
        scrub(value, gone);
    }
}

fn blank(object: &mut Object, words: &[String]) {
    match object {
        Object::String(..) => {
            let text = decode_text_string(object).unwrap_or_default();
            let text = super::pages::normal(&text);
            if words.iter().any(|word| text.contains(word.as_str())) {
                *object = text_string("");
            }
        }
        Object::Array(items) => {
            for item in items {
                blank(item, words);
            }
        }
        Object::Dictionary(entries) => blank_entries(entries, words),
        Object::Stream(stream) => blank_entries(&mut stream.dict, words),
        _ => {}
    }
}

fn blank_entries(entries: &mut Dictionary, words: &[String]) {
    for (_, value) in entries.iter_mut() {
        blank(value, words);
    }
}

impl Pdf {
    pub(super) fn resolve(&self, object: &Object) -> Object {
        match self.document.dereference(object) {
            Ok((_, found)) => found.clone(),
            Err(_) => Object::Null,
        }
    }

    pub(super) fn dictionary(&self, object: &Object) -> Dictionary {
        match self.resolve(object) {
            Object::Dictionary(found) => found,
            _ => Dictionary::new(),
        }
    }

    pub(super) fn array(&self, object: &Object) -> Vec<Object> {
        match self.resolve(object) {
            Object::Array(found) => found,
            _ => Vec::new(),
        }
    }

    fn inherited(&self, page: ObjectId, key: &[u8]) -> Option<Object> {
        let mut id = page;
        for _ in 0..MAX_DEPTH {
            let node = self.document.get_dictionary(id).ok()?;
            if let Ok(value) = node.get(key) {
                let value = self.resolve(value);
                if !value.is_null() {
                    return Some(value);
                }
            }
            id = node.get(b"Parent").ok()?.as_reference().ok()?;
        }
        None
    }

    pub(super) fn page_mut(&mut self, id: ObjectId) -> Result<&mut Dictionary, ToolError> {
        self.document.get_dictionary_mut(id).map_err(failed)
    }

    pub(super) fn rectangle(&self, value: &Object) -> Option<[f32; 4]> {
        let sides: Vec<f32> = self
            .array(value)
            .iter()
            .filter_map(|side| self.resolve(side).as_float().ok())
            .collect();
        let [a, b, c, d] = sides[..] else {
            return None;
        };
        let found = [a.min(c), b.min(d), a.max(c), b.max(d)];
        (found[2] - found[0] >= 1.0 && found[3] - found[1] >= 1.0).then_some(found)
    }

    fn visible(&self, page: ObjectId) -> [f32; 4] {
        let get = |key: &[u8]| self.rectangle(&self.inherited(page, key)?);
        let media = get(b"MediaBox").unwrap_or(LETTER);
        let Some(crop) = get(b"CropBox") else {
            return media;
        };
        let both = [
            media[0].max(crop[0]),
            media[1].max(crop[1]),
            media[2].min(crop[2]),
            media[3].min(crop[3]),
        ];
        if both[2] - both[0] >= 1.0 && both[3] - both[1] >= 1.0 {
            both
        } else {
            media
        }
    }

    pub(super) fn rotation(&self, page: ObjectId) -> i64 {
        self.inherited(page, b"Rotate")
            .and_then(|value| value.as_float().ok())
            .map_or(0, |value| (value as i64).rem_euclid(360) / 90 * 90)
    }

    pub(super) fn shown_size(&self, page: ObjectId) -> (f32, f32) {
        let [left, bottom, right, top] = self.visible(page);
        let (width, height) = (right - left, top - bottom);
        if self.rotation(page) % 180 == 0 {
            (width, height)
        } else {
            (height, width)
        }
    }

    pub(super) fn crop(
        &mut self,
        page: ObjectId,
        [left, top, right, bottom]: [f32; 4],
    ) -> Result<(), ToolError> {
        let area = self.visible(page);
        let [west, south, east, north] = match self.rotation(page) {
            90 => [top, left, bottom, right],
            180 => [right, top, left, bottom],
            270 => [bottom, right, top, left],
            _ => [left, bottom, right, top],
        };
        let cut = [
            area[0] + west,
            area[1] + south,
            area[2] - east,
            area[3] - north,
        ];
        if [left, top, right, bottom].iter().any(|side| *side < 0.0)
            || cut[2] - cut[0] < 10.0
            || cut[3] - cut[1] < 10.0
        {
            return Err(refuse("Too little of the page would be left"));
        }
        let cut: Vec<Object> = cut.map(Object::from).to_vec();
        let page = self.page_mut(page)?;
        page.set("CropBox", cut);
        for key in ["TrimBox", "ArtBox", "BleedBox"] {
            page.remove(key.as_bytes());
        }
        Ok(())
    }

    pub(super) fn find_pages(&self) -> Vec<ObjectId> {
        let listed: Vec<ObjectId> = self.document.page_iter().collect();
        if !listed.is_empty() {
            return listed;
        }
        self.document
            .objects
            .iter()
            .filter(|(_, object)| {
                object
                    .as_dict()
                    .is_ok_and(|entries| entries.has_type(b"Page"))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    fn flatten(&mut self, pages: &[ObjectId]) -> Result<ObjectId, ToolError> {
        let root = self.document.new_object_id();
        let mut seen = HashSet::new();
        let mut kids = Vec::new();
        for page in pages {
            let mut entries = self.document.get_dictionary(*page).map_err(failed)?.clone();
            for key in INHERITED {
                if !entries.has(key)
                    && let Some(value) = self.inherited(*page, key)
                {
                    entries.set(key, value);
                }
            }
            if !entries.has(b"MediaBox") {
                entries.set("MediaBox", LETTER.map(Object::from).to_vec());
            }
            kids.push((*page, entries, seen.insert(*page)));
        }
        let mut ids = Vec::new();
        for (page, mut entries, first) in kids {
            entries.set("Parent", root);
            entries.set("Type", "Page");
            if first {
                self.document.set_object(page, entries);
                ids.push(Object::Reference(page));
            } else {
                entries.remove(b"Annots");
                ids.push(self.document.add_object(entries).into());
            }
        }
        let count = ids.len() as i64;
        self.document.set_object(
            root,
            dictionary! { "Type" => "Pages", "Kids" => ids, "Count" => count },
        );
        Ok(root)
    }

    pub(super) fn set_pages(&mut self, pages: &[ObjectId]) -> Result<(), ToolError> {
        if pages.is_empty() {
            return Err(refuse("At least one page has to stay"));
        }
        let before = self.find_pages();
        let root = self.flatten(pages)?;
        if self.document.catalog().is_err() {
            let catalog = self
                .document
                .add_object(dictionary! { "Type" => "Catalog" });
            self.document.trailer.set("Root", catalog);
        }
        self.document
            .catalog_mut()
            .map_err(failed)?
            .set("Pages", root);
        if before == pages {
            return Ok(());
        }
        let mut gone: HashSet<ObjectId> = before
            .into_iter()
            .filter(|id| !pages.contains(id))
            .collect();
        let widgets: Vec<ObjectId> = gone
            .iter()
            .filter_map(|id| self.document.get_dictionary(*id).ok()?.get(b"Annots").ok())
            .flat_map(|notes| self.array(notes))
            .filter_map(|note| note.as_reference().ok())
            .collect();
        gone.extend(widgets);
        for id in &gone {
            self.document.objects.remove(id);
        }
        for object in self.document.objects.values_mut() {
            scrub(object, &gone);
        }
        self.drop_empty_fields();
        let catalog = self.document.catalog_mut().map_err(failed)?;
        for key in ["StructTreeRoot", "MarkInfo", "PageLabels"] {
            catalog.remove(key.as_bytes());
        }
        if !gone.is_empty() {
            for key in ["Outlines", "Threads", "PieceInfo"] {
                catalog.remove(key.as_bytes());
            }
        }
        Ok(())
    }

    fn drop_empty_fields(&mut self) {
        let Some(mut form) = self.form() else {
            return;
        };
        let fields = form.get(b"Fields").map(|fields| self.array(fields));
        let kept: Vec<Object> = fields
            .unwrap_or_default()
            .into_iter()
            .filter(|field| self.is_used(field, 0))
            .collect();
        form.set("Fields", kept);
        self.set_form(form);
    }

    fn is_used(&self, field: &Object, depth: usize) -> bool {
        let entries = self.dictionary(field);
        if entries.is_empty() || depth > MAX_DEPTH {
            return false;
        }
        match entries.get(b"Kids") {
            Ok(kids) => self
                .array(kids)
                .iter()
                .any(|kid| self.is_used(kid, depth + 1)),
            Err(_) => true,
        }
    }

    pub(super) fn form(&self) -> Option<Dictionary> {
        let form = self.document.catalog().ok()?.get(b"AcroForm").ok()?;
        Some(self.dictionary(form)).filter(|form| !form.is_empty())
    }

    pub(super) fn set_form(&mut self, form: Dictionary) {
        let id = self.document.add_object(form);
        if let Ok(catalog) = self.document.catalog_mut() {
            catalog.set("AcroForm", id);
        }
    }

    pub(super) fn forget(&mut self, words: &[String]) -> Result<(), ToolError> {
        self.document.trailer.remove(b"Info");
        let catalog = self.document.catalog_mut().map_err(failed)?;
        for key in [
            "Metadata",
            "Names",
            "Outlines",
            "StructTreeRoot",
            "MarkInfo",
            "OpenAction",
            "AA",
            "AF",
            "Collection",
            "PieceInfo",
            "Threads",
        ] {
            catalog.remove(key.as_bytes());
        }
        self.document.prune_objects();
        if !words.is_empty() {
            for object in self.document.objects.values_mut() {
                blank(object, words);
            }
        }
        Ok(())
    }

    pub(super) fn import(&mut self, bytes: &[u8]) -> Result<Vec<Stream>, ToolError> {
        let mut other = Document::load_mem(bytes).map_err(failed)?;
        other.renumber_objects_with(self.document.max_id + 1);
        let other = Pdf {
            document: other,
            protection: None,
            owner: true,
        };
        let mut forms = Vec::new();
        for page in other.document.page_iter() {
            let (width, height) = other.shown_size(page);
            let resources = other
                .inherited(page, b"Resources")
                .unwrap_or_else(|| Dictionary::new().into());
            let mut entries = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), width.into(), height.into()],
                "Resources" => resources,
            };
            if let Ok(group) = other
                .document
                .get_dictionary(page)
                .and_then(|page| page.get(b"Group"))
            {
                entries.set("Group", group.clone());
            }
            let content = other.document.get_page_content(page);
            forms.push(Stream::new(entries, content));
        }
        self.document.max_id = self.document.max_id.max(other.document.max_id);
        self.document.objects.extend(other.document.objects);
        Ok(forms)
    }

    pub(super) fn stamp(
        &mut self,
        pages: &[ObjectId],
        overlays: &[u8],
        behind: bool,
    ) -> Result<(), ToolError> {
        let forms = self.import(overlays)?;
        for (page, form) in pages.iter().zip(forms) {
            let [left, bottom, right, top] = self.visible(*page);
            let place = match self.rotation(*page) {
                90 => [0.0, 1.0, -1.0, 0.0, right, bottom],
                180 => [-1.0, 0.0, 0.0, -1.0, right, top],
                270 => [0.0, -1.0, 1.0, 0.0, left, top],
                _ => [1.0, 0.0, 0.0, 1.0, left, bottom],
            };
            let mut resources = self
                .inherited(*page, b"Resources")
                .map(|found| self.dictionary(&found))
                .unwrap_or_default();
            let mut drawings = resources
                .get(b"XObject")
                .map(|found| self.dictionary(found))
                .unwrap_or_default();
            let name = (1..)
                .map(|number| format!("Universal{number}"))
                .find(|name| !drawings.has(name.as_bytes()))
                .unwrap_or_default();
            let form = self.document.add_object(form);
            drawings.set(name.as_bytes(), form);
            resources.set("XObject", drawings);
            let matrix = place.map(|part| part.to_string()).join(" ");
            let draw = format!("q {matrix} cm /{name} Do Q\n");
            let (before, after) = if behind {
                (format!("{draw}q\n"), "\nQ\n".to_owned())
            } else {
                ("q\n".to_owned(), format!("\nQ\n{draw}"))
            };
            let mut contents = vec![self.stream(before)];
            contents.extend(
                self.document
                    .get_page_contents(*page)
                    .into_iter()
                    .map(Object::Reference),
            );
            contents.push(self.stream(after));
            let page = self.page_mut(*page)?;
            page.set("Resources", resources);
            page.set("Contents", contents);
        }
        Ok(())
    }

    fn stream(&mut self, content: String) -> Object {
        let stream = Stream::new(Dictionary::new(), content.into_bytes());
        self.document.add_object(stream).into()
    }
}

pub fn merge(parts: Vec<Pdf>) -> Result<Pdf, ToolError> {
    let mut parts = parts.into_iter();
    let mut whole = parts.next().ok_or_else(|| refuse("Choose files first"))?;
    let mut pages = whole.find_pages();
    let mut form = whole.form();
    for mut part in parts {
        part.document
            .renumber_objects_with(whole.document.max_id + 1);
        let more = part.find_pages();
        part.flatten(&more)?;
        let other = part.form();
        whole.document.max_id = part.document.max_id;
        if part.document.version > whole.document.version {
            whole.document.version = part.document.version;
        }
        whole.document.objects.extend(part.document.objects);
        pages.extend(more);
        form = match (form, other) {
            (Some(form), Some(other)) => Some(whole.join_forms(form, &other)),
            (form, other) => form.or(other),
        };
    }
    let root = whole.flatten(&pages)?;
    let catalog = whole.document.catalog_mut().map_err(failed)?;
    catalog.set("Pages", root);
    for key in ["StructTreeRoot", "MarkInfo", "PageLabels", "Metadata"] {
        catalog.remove(key.as_bytes());
    }
    if let Some(form) = form {
        whole.set_form(form);
    }
    Ok(whole)
}

impl Pdf {
    fn join_forms(&mut self, mut form: Dictionary, other: &Dictionary) -> Dictionary {
        let list = |pdf: &Self, form: &Dictionary| {
            form.get(b"Fields")
                .map(|fields| pdf.array(fields))
                .unwrap_or_default()
        };
        let mut fields = list(self, &form);
        let name = |pdf: &Self, field: &Object| {
            let entries = pdf.dictionary(field);
            decode_text_string(&pdf.resolve(entries.get(b"T").ok()?)).ok()
        };
        let mut names: HashSet<String> = fields
            .iter()
            .filter_map(|field| name(self, field))
            .collect();
        for field in list(self, other) {
            if let Some(own) = name(self, &field)
                && !names.insert(own.clone())
            {
                let fresh = (2..)
                    .map(|number| format!("{own} ({number})"))
                    .find(|fresh| names.insert(fresh.clone()))
                    .unwrap_or_default();
                if let Ok(id) = field.as_reference()
                    && let Ok(entries) = self.document.get_dictionary_mut(id)
                {
                    entries.set("T", text_string(&fresh));
                }
            }
            fields.push(field);
        }
        form.set("Fields", fields);
        form.remove(b"XFA");
        if !form.has(b"DR")
            && let Ok(resources) = other.get(b"DR")
        {
            form.set("DR", resources.clone());
        }
        form
    }
}
