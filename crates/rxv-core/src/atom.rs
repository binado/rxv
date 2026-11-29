use atom_syndication::{Entry, Feed, extension::ExtensionMap};
use roxmltree::{Document, Node};

use crate::error::{Error, Result};

pub(crate) const ATOM: &str = "http://www.w3.org/2005/Atom";
pub(crate) const ARXIV: &str = "http://arxiv.org/schemas/atom";

pub(crate) struct AtomFeed<'xml> {
    source: Document<'xml>,
    pub feed: Feed,
}

impl<'xml> AtomFeed<'xml> {
    pub fn parse(xml: &'xml str) -> Result<Self> {
        let source = Document::parse(xml).map_err(|e| Error::Feed(e.into()))?;
        let root = source.root_element();
        if !root.has_tag_name((ATOM, "feed")) {
            return Err(Error::Feed("the response is not an Atom feed".into()));
        }
        if qualified_name(root) != "feed" {
            return Err(Error::Feed("prefixed Atom feeds are unsupported".into()));
        }
        if root
            .children()
            .filter(Node::is_element)
            .any(|node| node.has_tag_name((ATOM, "entry")) != (qualified_name(node) == "entry"))
        {
            return Err(Error::Feed("unsupported Atom entry namespace".into()));
        }
        let feed = xml
            .parse()
            .map_err(|e: atom_syndication::Error| Error::Feed(e.into()))?;
        Ok(Self { source, feed })
    }

    pub fn root(&self) -> Node<'_, 'xml> {
        self.source.root_element()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&Entry, Node<'_, 'xml>)> {
        self.feed.entries.iter().zip(
            self.root()
                .children()
                .filter(|node| node.has_tag_name((ATOM, "entry"))),
        )
    }
}

pub(crate) fn normalized(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

pub(crate) fn child<'a, 'xml>(
    parent: Node<'a, 'xml>,
    namespace: &str,
    name: &str,
) -> Option<Node<'a, 'xml>> {
    parent
        .children()
        .find(|node| node.has_tag_name((namespace, name)))
}

pub(crate) fn node_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|node| node.text())
        .collect()
}

pub(crate) fn extension_field(
    extensions: &ExtensionMap,
    parent: Node<'_, '_>,
    namespace: &str,
    name: &str,
    attribute: Option<&str>,
) -> Option<String> {
    let node = child(parent, namespace, name)?;
    let qualified = qualified_name(node);
    if let Some((prefix, _)) = qualified.split_once(':') {
        let index = node
            .prev_siblings()
            .skip(1)
            .filter(|sibling| sibling.is_element() && qualified_name(*sibling) == qualified)
            .count();
        let extension = extensions.get(prefix)?.get(name)?.get(index)?;
        match attribute {
            Some(attribute) => extension.attrs.get(attribute).cloned(),
            None => extension.value.as_deref().and_then(normalized),
        }
    } else {
        // atom_syndication's extension map only contains prefixed names.
        match attribute {
            Some(attribute) => node.attribute(attribute).map(str::to_owned),
            None => normalized(&node_text(node)),
        }
    }
}

fn qualified_name<'xml>(node: Node<'_, 'xml>) -> &'xml str {
    let element = &node.document().input_text()[node.range()];
    element[1..]
        .split([' ', '\t', '\r', '\n', '/', '>'])
        .next()
        .unwrap_or_default()
}
