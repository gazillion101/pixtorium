#!/usr/bin/env python3
"""OM-22: makes the Cartoon portrait models (DCT-Net, Apache-2.0).

Reads the authors' TensorFlow graphs (each style's `cartoon_h.pb`, the head
network, and `cartoon_bg.pb`, the background network; the 3D style has one
graph for both) as downloaded from ModelScope (`iic/cv_unet_person-image-
cartoon{,-3d,-handdrawn,-sketch}_compound-models`), converts them with
tf2onnx, puts the two networks of a style in one ONNX file (the background
one's names start with `bg_`) and stores the weights at half precision, which
changes no pixel of the output by more than one level of 255.

    python3 scripts/export_cartoon_models.py STYLE HEAD.pb [BACKGROUND.pb] OUT.onnx

The files on the site were made from this code and answer the same, not byte for byte. Needs tensorflow, tf2onnx and onnx. Upload the files to
pixtorium.com/downloads/models/ (deploy/README.md) and pin their SHA-256 in
src/ai/mod.rs.
"""
import sys
import numpy as np
import onnx
import tensorflow as tf
import tf2onnx
from onnx import TensorProto, compose, helper, numpy_helper


def convert(pb):
    graph = tf.compat.v1.GraphDef()
    graph.ParseFromString(open(pb, 'rb').read())
    model, _ = tf2onnx.convert.from_graph_def(
        graph, input_names=['input_image:0'], output_names=['output_image:0'], opset=17)
    return model


def clean(name):
    return name[:-2] if name.endswith(':0') else name


def half(model):
    """Weights stored as float16, widened again by a Cast when loaded."""
    g = model.graph
    inits, casts = [], []
    for t in g.initializer:
        a = numpy_helper.to_array(t)
        if a.dtype == np.float32 and a.size >= 64:
            h = numpy_helper.from_array(a.astype(np.float16), t.name + '_f16')
            inits.append(h)
            casts.append(helper.make_node('Cast', [h.name], [t.name], to=TensorProto.FLOAT))
        else:
            inits.append(t)
    nodes = list(g.node)
    del g.initializer[:]
    g.initializer.extend(inits)
    del g.node[:]
    g.node.extend(casts + nodes)


def main(head, bg, out):
    model = convert(head)
    if bg:
        model = compose.merge_models(model, compose.add_prefix(convert(bg), 'bg_'), io_map=[])
    half(model)
    for n in model.graph.node:
        n.input[:] = [clean(i) for i in n.input]
        n.output[:] = [clean(o) for o in n.output]
    for v in list(model.graph.input) + list(model.graph.output) + list(model.graph.value_info):
        v.name = clean(v.name)
    for t in model.graph.initializer:
        t.name = clean(t.name)
    onnx.checker.check_model(model)
    onnx.save(model, out)


if __name__ == '__main__':
    args = sys.argv[2:]
    main(args[0], args[1] if len(args) == 3 else None, args[-1])
