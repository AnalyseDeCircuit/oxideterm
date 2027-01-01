mod archive;
mod build;
mod cloud;
mod docker;
pub(crate) mod docs;
mod files;
mod forge;
mod git;
mod js;
mod kubernetes;
mod net;
mod ops;
mod py_go;
mod rust;
mod search;
mod shared;
mod system;
mod systemd;
mod view;

use crate::{
    Lens, LensCell, LensDescriptor, LensDocument, LensFamily, LensNode, LensTable, OutputLine,
    SummaryBadge,
};

pub static FAMILIES: &[LensFamily] = &[
    docker::FAMILY,
    kubernetes::FAMILY,
    systemd::FAMILY,
    system::FAMILY,
    git::FAMILY,
    forge::FAMILY,
    cloud::FAMILY,
    net::FAMILY,
    files::FAMILY,
    search::FAMILY,
    rust::FAMILY,
    js::FAMILY,
    py_go::FAMILY,
    ops::FAMILY,
    archive::FAMILY,
    view::FAMILY,
    build::FAMILY,
    docs::FAMILY,
];

struct Rows<F> {
    table: LensTable,
    parse: F,
}

fn rows<const N: usize>(
    descriptor: LensDescriptor,
    labels: [&str; N],
    parse: fn(&str) -> Option<[LensCell; N]>,
) -> Box<dyn Lens> {
    table_rows(descriptor, labels, |_| false, parse)
}

fn table_rows<const N: usize>(
    descriptor: LensDescriptor,
    labels: [&str; N],
    right: impl Fn(&str) -> bool,
    parse: impl Fn(&str) -> Option<[LensCell; N]> + Send + 'static,
) -> Box<dyn Lens> {
    session(
        descriptor,
        Rows {
            table: LensTable::new(labels, right),
            parse,
        },
    )
}

impl<const N: usize, F: Fn(&str) -> Option<[LensCell; N]> + Send> Parser for Rows<F> {
    fn push(&mut self, line: &str) {
        if let Some(row) = (self.parse)(line) {
            self.table.push_row(row);
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

trait Parser: Send {
    fn push(&mut self, line: &str);
    fn body(&self) -> Option<LensNode>;
    fn summary(&self) -> Vec<SummaryBadge> {
        Vec::new()
    }
    fn subtitle(&self) -> Option<String> {
        None
    }
}

struct Session<P> {
    descriptor: LensDescriptor,
    parser: P,
    exit_status: Option<i32>,
}

fn session(descriptor: LensDescriptor, parser: impl Parser + 'static) -> Box<dyn Lens> {
    Box::new(Session {
        descriptor,
        parser,
        exit_status: None,
    })
}

impl<P: Parser> Lens for Session<P> {
    fn id(&self) -> &'static str {
        self.descriptor.id
    }

    fn push_line(&mut self, line: &OutputLine) {
        self.parser.push(line.text.trim_end_matches(['\r', '\n']));
    }

    fn finish(&mut self, exit_status: Option<i32>) {
        self.exit_status = exit_status;
    }

    fn render(&mut self) -> Option<LensDocument> {
        Some(LensDocument {
            lens_id: self.id().into(),
            title: self.descriptor.title.into(),
            body: self.parser.body()?,
            subtitle: self.parser.subtitle(),
            summary: self.parser.summary(),
            exit_status: self.exit_status,
        })
    }
}
