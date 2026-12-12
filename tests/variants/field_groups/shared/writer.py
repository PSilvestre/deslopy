from block import Block


def read(block: Block, value: str):
    return block.add_slice(value)


def loop(block: Block, value: str):
    return block.add_slice(value)


def output(block: Block, value: str):
    if value in block.slices:
        block.outputs.append(block.slices[value])
