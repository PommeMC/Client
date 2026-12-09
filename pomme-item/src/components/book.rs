//! The pages of writable and written books.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::write_utf;
use pomme_registry::builtin::DataComponentKind;

use super::Component;
use super::codec::{Text, write_bool, write_list, write_optional, write_var_i32};
use crate::hash::{Names, Value};

/// Vanilla `Filterable`: what the player wrote, and what the text filter left
/// of it when it changed something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filterable<T> {
    pub raw: T,
    pub filtered: Option<T>,
}

impl<T> Filterable<T> {
    /// `Filterable.get`.
    pub fn get(&self, filtering_enabled: bool) -> &T {
        match &self.filtered {
            Some(filtered) if filtering_enabled => filtered,
            _ => &self.raw,
        }
    }
}

fn read_filterable<T>(
    r: &mut Reader,
    read: impl Fn(&mut Reader) -> DecodeResult<T>,
) -> DecodeResult<Filterable<T>> {
    let raw = read(r)?;
    let filtered = r.optional(&read)?;
    Ok(Filterable { raw, filtered })
}

fn write_filterable<T>(buf: &mut Vec<u8>, value: &Filterable<T>, write: impl Fn(&mut Vec<u8>, &T)) {
    write(buf, &value.raw);
    write_optional(buf, &value.filtered, |buf, filtered| write(buf, filtered));
}

fn read_string(max: usize) -> impl Fn(&mut Reader) -> DecodeResult<String> {
    move |r| r.utf(max).map(str::to_owned)
}

fn write_string(buf: &mut Vec<u8>, value: &str) {
    write_utf(buf, value);
}

/// Vanilla `WritableBookContent`: the pages a book and quill holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WritableBookContent {
    pub pages: Vec<Filterable<String>>,
}

impl WritableBookContent {
    /// `WritableBookContent.MAX_PAGES`.
    const MAX_PAGES: usize = 100;
    /// `WritableBookContent.PAGE_EDIT_LENGTH`.
    const PAGE_LENGTH: usize = 1024;
}

impl Component for WritableBookContent {
    const KIND: DataComponentKind = DataComponentKind::WritableBookContent;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let pages = r.list(Self::MAX_PAGES, |r| {
            read_filterable(r, read_string(Self::PAGE_LENGTH))
        })?;
        Ok(Self { pages })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.pages, |buf, page| {
            write_filterable(buf, page, |buf, s| write_string(buf, s));
        });
    }

    // TODO: the `CODEC` form isn't written, so a click on a stack holding
    // one can't send its hash from here.
    fn value(&self, _: &dyn Names) -> Option<Value> {
        None
    }
}

/// Vanilla `WrittenBookContent`: a signed book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenBookContent {
    pub title: Filterable<String>,
    pub author: String,
    pub generation: i32,
    pub pages: Vec<Filterable<Text>>,
    pub resolved: bool,
}

impl WrittenBookContent {
    /// `WrittenBookContent.TITLE_MAX_LENGTH`.
    const TITLE_LENGTH: usize = 32;
}

impl Component for WrittenBookContent {
    const KIND: DataComponentKind = DataComponentKind::WrittenBookContent;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            title: read_filterable(r, read_string(Self::TITLE_LENGTH))?,
            author: r.utf(pomme_protocol::codec::MAX_STRING_LENGTH)?.to_owned(),
            generation: r.var_i32()?,
            pages: r.list(usize::MAX, |r| read_filterable(r, Text::read))?,
            resolved: r.bool()?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_filterable(buf, &self.title, |buf, s| write_string(buf, s));
        write_utf(buf, &self.author);
        write_var_i32(buf, self.generation);
        write_list(buf, &self.pages, |buf, page| {
            write_filterable(buf, page, |buf, text| text.write(buf));
        });
        write_bool(buf, self.resolved);
    }

    // TODO: the `CODEC` form isn't written, so a click on a stack holding
    // one can't send its hash from here.
    fn value(&self, _: &dyn Names) -> Option<Value> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_book_round_trips_with_its_filtered_page() {
        let book = WrittenBookContent {
            title: Filterable {
                raw: "Title".into(),
                filtered: None,
            },
            author: "Author".into(),
            generation: 1,
            pages: vec![Filterable {
                raw: Text::literal("raw"),
                filtered: Some(Text::literal("***")),
            }],
            resolved: true,
        };
        let read = WrittenBookContent::from_bytes(&book.to_bytes()).expect("reads back");
        assert_eq!(read, book);
        assert_eq!(read.pages[0].get(true), &Text::literal("***"));
        assert_eq!(read.pages[0].get(false), &Text::literal("raw"));
    }

    #[test]
    fn a_writable_book_round_trips() {
        let book = WritableBookContent {
            pages: vec![Filterable {
                raw: "page".into(),
                filtered: None,
            }],
        };
        assert_eq!(
            WritableBookContent::from_bytes(&book.to_bytes()),
            Some(book)
        );
    }
}
