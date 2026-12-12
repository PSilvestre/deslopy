from block import Block


def read(block: Block, value: str):
    key = f"slice{len(block.slices)}"
    block.slices[key] = value
    return key


def loop(block: Block, value: str):
    key = f"slice{len(block.slices)}"
    block.slices[key] = value
    return key


def output(block: Block, value: str):
    if value in block.slices:
        block.outputs.append(block.slices[value])
