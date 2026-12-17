"""Developer-only conversion with onnx 1.18.0. No network activity."""
import hashlib
from pathlib import Path
import sys
import numpy as np
import onnx
from onnx import helper as h, TensorProto as T

data = Path(sys.argv[1]).read_bytes()
if hashlib.sha256(data).hexdigest() != '3241ac4ad8aa35bdaf33946776db29f7c283a413aa0b0dacb9483594b4531aad':
    raise ValueError("Unexpected upstream model")
model = onnx.load_from_string(data)
g = model.graph
nodes = []
for node in g.node:
    if node.op_type == 'HardSwish':
        tmp = node.name + '_gate'
        nodes.append(h.make_node('HardSigmoid', node.input, [tmp], alpha=1/6, beta=0.5))
        nodes.append(h.make_node('Mul', [node.input[0], tmp], node.output))
    else:
        if node.op_type == 'Resize':
            for index in (1, 2):
                name = node.name + '_empty_' + str(index)
                g.initializer.append(h.make_tensor(name, T.FLOAT, [0], []))
                node.input[index] = name
        nodes.append(node)
del g.node[:]
g.node.extend(nodes)
model.ir_version = 7
model.opset_import[0].version = 11
onnx.checker.check_model(model, full_check=True)
onnx.save(model, 'assets/selfie.onnx')
if len(sys.argv) > 2:
    import onnxruntime as rt
    pixels = np.fromfile(sys.argv[2], np.uint8).reshape(256,256,4)[:,:,:3]
    x = pixels.transpose(2,0,1)[None].astype('float32') / 255
    def predict(net):
        return rt.InferenceSession(net.SerializeToString(), providers=["CPUExecutionProvider"]).run(None, {"pixel_values": x})[0]
    a = predict(onnx.load_from_string(data))
    b = predict(model)
    print("Maximum probability difference", np.max(np.abs(a-b)))
    np.testing.assert_allclose(a, b, atol=1e-4)
    a.tofile('artifacts/reference-mask.f32')
