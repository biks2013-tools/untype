# VoicePrint.mlmodelc

The model with which untype tells the user's voice from the voices of others ("Only my voice", `voice_model.rs`).

- **Model:** ERes2Net-base, `iic/speech_eres2net_base_200k_sv_zh-cn_16k-common` of 3D-Speaker (Alibaba, https://github.com/modelscope/3D-Speaker),
  Apache License 2.0. Taken as ONNX from the release `speaker-recongition-models` of https://github.com/k2-fsa/sherpa-onnx.
- **Changed:** fixed to 1.5 s of sound (148 frames of 80 bands), converted to Core ML with 16-bit numbers and compiled
  (`test_scripts/voice-lab/convert_model.py`, `xcrun coremlcompiler`). Likeness of its prints to those of the ONNX model: 0.9998.
- **Strangers' voices** (`crates/untype-mac/src/voice_strangers.bin`): 460 prints computed with this model from FLEURS
  (Google, https://huggingface.co/datasets/google/fleurs), Creative Commons Attribution 4.0. No recording and no user's voice is in it.
