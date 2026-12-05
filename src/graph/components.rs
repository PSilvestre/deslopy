//! Strongly connected components: the sets of nodes in which each reaches
//! every other (Tarjan's algorithm, with a stack of its own instead of
//! recursion, so a long chain cannot overflow the thread's).

const UNSEEN: usize = usize::MAX;

/// Each component of two or more nodes, sorted, in order of their first node.
/// `edges[node]` are the nodes `node` reaches in one step.
pub(crate) fn circles(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let count = edges.len();
    let mut search = Search {
        edges,
        index: vec![UNSEEN; count],
        low: vec![0; count],
        on_stack: vec![false; count],
        stack: Vec::new(),
        next: 0,
        found: Vec::new(),
    };
    for start in 0..count {
        if search.index[start] == UNSEEN {
            search.from(start);
        }
    }
    search.found.sort();
    search.found
}

struct Search<'e> {
    edges: &'e [Vec<usize>],
    index: Vec<usize>,
    low: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next: usize,
    found: Vec<Vec<usize>>,
}

impl Search<'_> {
    /// Every node `start` reaches that is not seen yet, depth first.
    fn from(&mut self, start: usize) {
        self.see(start);
        let mut work = vec![(start, 0)];
        while let Some(&(node, edge)) = work.last() {
            if let Some(&to) = self.edges[node].get(edge) {
                work.last_mut().expect("the node just seen").1 += 1;
                if self.index[to] == UNSEEN {
                    self.see(to);
                    work.push((to, 0));
                } else if self.on_stack[to] {
                    self.low[node] = self.low[node].min(self.index[to]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                self.low[parent] = self.low[parent].min(self.low[node]);
            }
            if self.low[node] == self.index[node] {
                self.close(node);
            }
        }
    }

    fn see(&mut self, node: usize) {
        self.index[node] = self.next;
        self.low[node] = self.next;
        self.next += 1;
        self.stack.push(node);
        self.on_stack[node] = true;
    }

    /// Takes the component whose first node is `node` off the stack.
    fn close(&mut self, node: usize) {
        let mut component = Vec::new();
        while let Some(member) = self.stack.pop() {
            self.on_stack[member] = false;
            component.push(member);
            if member == node {
                break;
            }
        }
        if component.len() > 1 {
            component.sort_unstable();
            self.found.push(component);
        }
    }
}
