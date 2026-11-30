use std::collections::BTreeMap;

use atom_syndication::{
    Feed,
    extension::{Extension, ExtensionMap},
};

use crate::error::{Error, Result};

pub(crate) const ARXIV: &str = "http://arxiv.org/schemas/atom";
pub(crate) const DC: &str = "http://purl.org/dc/elements/1.1/";

pub(crate) fn parse(xml: &str) -> Result<Feed> {
    xml.parse()
        .map_err(|error: atom_syndication::Error| Error::Feed(error.into()))
}

pub(crate) fn normalized(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Find a prefixed extension with a namespace declared on the element, entry, or feed.
pub(crate) fn extension<'a>(
    extensions: &'a ExtensionMap,
    namespaces: &[&BTreeMap<String, String>],
    namespace: &str,
    name: &str,
) -> Option<&'a Extension> {
    self::extensions(extensions, namespaces, namespace, name).next()
}

pub(crate) fn extensions<'a>(
    extensions: &'a ExtensionMap,
    namespaces: &[&BTreeMap<String, String>],
    namespace: &str,
    name: &str,
) -> impl Iterator<Item = &'a Extension> {
    extensions.iter().flat_map(move |(prefix, names)| {
        names
            .get(name)
            .into_iter()
            .flatten()
            .filter(move |extension| {
                // atom_syndication stores xmlns:prefix under its local attribute name.
                extension
                    .attrs
                    .get(prefix)
                    .or_else(|| namespaces.iter().find_map(|scope| scope.get(prefix)))
                    .is_some_and(|uri| uri == namespace)
            })
    })
}
