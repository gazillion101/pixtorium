import os, sys, torch, numpy as np, onnx, onnxruntime as ort, hashlib, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from style_train import TransformerNet
ck, out = sys.argv[1], sys.argv[2]
net = TransformerNet().eval(); net.load_state_dict(torch.load(ck, map_location="cpu"))
x = torch.rand(1, 3, 256, 320)
torch.onnx.export(net, x, out, input_names=["image"], output_names=["painted"],
    dynamic_axes={"image": {2: "h", 3: "w"}, "painted": {2: "h", 3: "w"}}, opset_version=17, dynamo=False)
m = onnx.load(out, load_external_data=False)
assert not any(t.data_location == 1 for t in m.graph.initializer), "external data"
onnx.checker.check_model(m)
s = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
worst = 0
for h, w in [(256, 320), (384, 512), (260, 344), (768, 1024)]:
    xi = torch.rand(1, 3, h, w)
    with torch.no_grad(): a = net(xi).numpy()
    b = s.run(None, {"image": xi.numpy()})[0]
    assert a.shape == b.shape == (1, 3, h, w)
    worst = max(worst, float(np.abs(a - b).max()))
print(os.path.basename(out), os.path.getsize(out), "max abs diff", worst, hashlib.sha256(open(out, "rb").read()).hexdigest())
