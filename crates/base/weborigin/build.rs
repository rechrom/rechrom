// Chromium 6c1d401f: net/tools/dafsa/make_dafsa.py and
// net/base/registry_controlled_domains/registry_controlled_domain.cc:181-335.
// Generate a reverse DAFSA for INCLUDE_PRIVATE_REGISTRIES. The wire format
// is local to this crate. The source list and its MPL notice stay in-tree.
use std::{collections::BTreeMap, env, fs, path::PathBuf};

#[derive(Default)]
struct Trie {
    rule: u8,
    children: BTreeMap<u8, Trie>,
}

#[derive(Default)]
struct Encoder {
    // Equivalent states have identical terminal rules and outgoing edges.
    states: BTreeMap<(u8, Vec<(u8, usize)>), usize>,
    bytes: Vec<u8>,
}

impl Encoder {
    fn intern(&mut self, node: Trie) -> usize {
        let edges: Vec<_> = node
            .children
            .into_iter()
            .map(|(label, child)| (label, self.intern(child)))
            .collect();
        let key = (node.rule, edges);
        if let Some(&position) = self.states.get(&key) {
            return position;
        }
        let edges = &key.1;
        assert!(edges.len() < 64);
        // Emit backwards, children before parents. An adjacent child needs
        // only its ASCII label. Other edges carry a relative LEB128 offset.
        for &(label, child) in edges.iter().rev() {
            let start = self.bytes.len();
            let mut delta = start - child;
            if delta != 0 {
                while delta >= 128 {
                    self.bytes.push(delta as u8 | 128);
                    delta >>= 7;
                }
                self.bytes.push(delta as u8);
                self.bytes[start..].reverse();
            }
            self.bytes
                .push(label | if start == child { 0 } else { 128 });
        }
        self.bytes.push((edges.len() as u8) << 2 | node.rule);
        let position = self.bytes.len();
        self.states.insert(key, position);
        position
    }
}

fn main() {
    const LIST: &str = "src/security/effective_tld_names.dat";
    println!("cargo:rerun-if-changed={LIST}");
    let mut root = Trie::default();
    for line in fs::read_to_string(LIST).unwrap().lines() {
        let entry = line.split("//").next().unwrap().trim();
        if entry.is_empty() {
            continue;
        }
        let (rule, host) = if let Some(name) = entry.strip_prefix("*.") {
            (2, name)
        } else if let Some(name) = entry.strip_prefix('!') {
            (3, name)
        } else {
            (1, entry)
        };
        let name = url::Host::parse(host)
            .expect("invalid PSL host")
            .to_string();
        assert!(name.is_ascii());
        let mut node = &mut root;
        for label in name.bytes().rev() {
            node = node.children.entry(label).or_default();
        }
        assert!(
            node.rule == 0 || node.rule == rule,
            "conflicting PSL entry {entry}"
        );
        node.rule = rule;
    }
    let mut graph = Encoder::default();
    graph.intern(root);
    graph.bytes.reverse();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("suffixes.bin"),
        graph.bytes,
    )
    .unwrap();
}
