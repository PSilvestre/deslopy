//! The hierarchy: the project, its top-level packages, and their modules. A
//! package's node is its `__init__.py`, or a module file at the top level.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct NodeId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum NodeKind {
    Workspace,
    Package,
    Module,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub name: String,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub depth: u32,
    /// Test code, and so is everything inside it (`Tree::is_test`).
    pub test: bool,
}

#[derive(Debug)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
    children: HashMap<(NodeId, NodeKind, String), NodeId>,
}

impl Default for Tree {
    fn default() -> Self {
        Tree::new()
    }
}

impl Tree {
    /// A tree with only the workspace.
    pub(crate) fn new() -> Tree {
        let root = Node {
            name: String::new(),
            kind: NodeKind::Workspace,
            parent: None,
            depth: 0,
            test: false,
        };
        Tree { nodes: vec![root], children: HashMap::new() }
    }

    pub(crate) fn root() -> NodeId {
        NodeId(0)
    }

    /// The child of `parent` with this kind and name, made if it is new.
    pub(crate) fn child(&mut self, parent: NodeId, kind: NodeKind, name: &str) -> NodeId {
        let key = (parent, kind, name.to_owned());
        if let Some(&id) = self.children.get(&key) {
            return id;
        }
        let id = NodeId(u32::try_from(self.nodes.len()).expect("fewer than 2^32 modules"));
        let parent_node = &self.nodes[parent.index()];
        self.nodes.push(Node {
            name: name.to_owned(),
            kind,
            parent: Some(parent),
            depth: parent_node.depth + 1,
            test: false,
        });
        self.children.insert(key, id);
        id
    }

    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }

    /// Every node, each after its parent.
    pub(crate) fn ids(&self) -> impl Iterator<Item = NodeId> + use<> {
        (0..self.nodes.len())
            .map(|index| NodeId(u32::try_from(index).expect("fewer than 2^32 modules")))
    }

    pub(crate) fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// `id`, then its parent, up to the root.
    pub(crate) fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |&id| self.parent(id))
    }

    pub(crate) fn common_ancestor(&self, mut a: NodeId, mut b: NodeId) -> NodeId {
        while self.node(a).depth > self.node(b).depth {
            a = self.parent(a).expect("a deeper node has a parent");
        }
        while self.node(b).depth > self.node(a).depth {
            b = self.parent(b).expect("a deeper node has a parent");
        }
        while a != b {
            a = self.parent(a).expect("nodes of one tree meet at its root");
            b = self.parent(b).expect("nodes of one tree meet at its root");
        }
        a
    }

    /// The package or module that `query` names, `pkg.mod`, with `-` for `_` too.
    pub(crate) fn find(&self, query: &str) -> Option<NodeId> {
        let normalized = query.replace('-', "_");
        self.ids().find(|&id| {
            self.node(id).kind != NodeKind::Workspace
                && (self.display(id) == query || self.display(id) == normalized)
        })
    }

    pub(crate) fn is_within(&self, id: NodeId, ancestor: NodeId) -> bool {
        self.ancestors(id).any(|a| a == ancestor)
    }

    /// The package `id` is in: itself, or its closest package ancestor.
    pub(crate) fn package_of(&self, id: NodeId) -> Option<NodeId> {
        self.ancestors(id).find(|&a| self.node(a).kind == NodeKind::Package)
    }

    pub(crate) fn is_test(&self, id: NodeId) -> bool {
        self.ancestors(id).any(|a| self.node(a).test)
    }

    /// `my_package.kinds.epoll` for a module, `.` for the project.
    pub(crate) fn display(&self, id: NodeId) -> String {
        let node = self.node(id);
        match node.kind {
            NodeKind::Package => node.name.clone(),
            NodeKind::Module => {
                let parent = self.parent(id).expect("a module has a parent");
                format!("{}.{}", self.display(parent), node.name)
            }
            NodeKind::Workspace => ".".to_owned(),
        }
    }
}

impl NodeId {
    fn index(self) -> usize {
        self.0 as usize
    }
}
