use serde_json::{Value, json};
use std::borrow::Cow;

// Protobuf JSON accepts both the schema name and lowerCamelCase. Use the
// spelling already in the document so reading and patching agree.
fn field_key<'a>(node: &Value, key: &'a str) -> Cow<'a, str> {
    if let Some((head, tail)) = key.split_once('_')
        && node.get(key).is_none()
    {
        let mut alias = head.to_owned();
        for word in tail.split('_') {
            let mut chars = word.chars();
            if let Some(c) = chars.next() {
                alias.push(c.to_ascii_uppercase());
                alias.push_str(chars.as_str());
            }
        }
        if node.get(&alias).is_some() {
            return Cow::Owned(alias);
        }
    }
    Cow::Borrowed(key)
}

pub fn at_path<'a>(cfg: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(cfg, |node, key| node.get(field_key(node, key).as_ref()))
}

/// Set one dotted path, creating objects and preserving protobuf JSON aliases.
pub fn set(cfg: &mut Value, path: &str, value: Value) {
    let keys: Vec<&str> = path.split('.').collect();
    let (last, parents) = keys.split_last().expect("a path has at least one key");
    let mut node = cfg;
    for key in parents {
        let key = field_key(node, key);
        node = &mut node[key.as_ref()];
        if !node.is_object() {
            *node = json!({});
        }
    }
    let key = field_key(node, last);
    node[key.as_ref()] = value;
}
