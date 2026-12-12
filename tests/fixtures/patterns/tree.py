from collections import deque


class Node:
    def mark(self, mark):
        queue = deque([self])
        while queue:
            node = queue.popleft()
            node.marked = mark
            queue.extend(node.children)

    def set_depth(self, depth):
        pending = deque([self])
        while pending:
            child = pending.popleft()
            if child.depth is None:
                child.depth = depth
            pending.extend(child.children)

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
