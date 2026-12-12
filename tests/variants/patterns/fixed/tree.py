from collections import deque


class Node:
    def walk(self):
        queue = deque([self])
        while queue:
            node = queue.popleft()
            yield node
            queue.extend(node.children)

    def mark(self, mark):
        for node in self.walk():
            node.marked = mark

    def set_depth(self, depth):
        for node in self.walk():
            if node.depth is None:
                node.depth = depth

    def stop_at_mark(self, depth):
        pending = deque([self])
        while pending:
            child = pending.popleft()
            if child.marked:
                continue
            child.depth = depth
            pending.extend(child.children)

    def depth_first(self, depth):
        pending = deque([self])
        while pending:
            child = pending.pop()
            child.depth = depth
            pending.extend(child.children)
