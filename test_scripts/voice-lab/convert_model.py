import onnx,torch,numpy as np,coremltools as ct,onnxruntime as ort,time,collections,sys
p='../models/3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common.onnx'; import onnxsim; o,ok=onnxsim.simplify(onnx.load(p),overwrite_input_shapes={'x':[1,148,80]}); assert ok; print(collections.Counter(n.op_type for n in o.graph.node)); print([ (i.name,[d.dim_param or d.dim_value for d in i.type.tensor_type.shape.dim]) for i in list(o.graph.input)+list(o.graph.output)])
from onnx2torch import convert
t=convert(o).eval(); x=torch.randn(1,148,80); s=ort.InferenceSession(p); r=s.run(None,{s.get_inputs()[0].name:x.numpy()})[0]
with torch.no_grad(): y=t(x).numpy()
c=lambda a,b:float((a*b).sum()/np.linalg.norm(a)/np.linalg.norm(b)); print('torch vs onnx',c(r,y))
j=torch.jit.trace(t,x)
m=ct.convert(j,inputs=[ct.TensorType(name='features',shape=(1,148,80),dtype=np.float32)],outputs=[ct.TensorType(name='embedding',dtype=np.float32)],minimum_deployment_target=ct.target.macOS14,compute_precision=ct.precision.FLOAT16,convert_to='mlprogram')
m.save('Voice.mlpackage')
for u in('ALL','CPU_AND_NE','CPU_ONLY'):
    q=ct.models.MLModel('Voice.mlpackage',compute_units=getattr(ct.ComputeUnit,u)); q.predict({'features':x.numpy()}); t0=time.time(); z=[q.predict({'features':x.numpy()})['embedding'] for _ in range(20)]; print(u,'%.1f ms'%((time.time()-t0)*50),'cosine',c(r,z[-1]))
