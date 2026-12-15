# Modelos de IA

Os modelos não vêm no repositório nem no instalador. O app baixa cada um do Hugging Face quando você
pede, sempre o mesmo arquivo: o tamanho e o SHA-256 ficam no código, e um arquivo diferente é
recusado. Cada modelo tem a própria licença, separada da licença MIT do Entrelinhas.

| Para quê | Modelo | Tamanho | De onde o app baixa | Licença |
|---|---|---:|---|---|
| Ditado; reuniões em PCs sem boa placa | Cohere Transcribe 2 Nano (Q8) | 528 MB | [handy-computer/cohere-transcribe-2.0-nano-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf), de [CohereLabs](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) | Apache-2.0 |
| Reuniões; ditado mais preciso | Cohere Transcribe 2 (Q8) | 2,4 GB | [handy-computer/cohere-transcribe-2.0-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf), de [CohereLabs](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) | Apache-2.0 |
| Quem falou | Nemotron 3 Diarization (ONNX) | 402 MB | [altunenes/parakeet-rs](https://huggingface.co/altunenes/parakeet-rs), de [NVIDIA](https://huggingface.co/nvidia/nemotron-3-diarization) | [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |
| Atas e perguntas | Gemma 4 E4B (QAT, Q4) | 5,2 GB | [google/gemma-4-E4B-it-qat-q4_0-gguf](https://huggingface.co/google/gemma-4-E4B-it-qat-q4_0-gguf) | [Apache-2.0](https://ai.google.dev/gemma/docs/gemma_4_license) |
| Atas e perguntas, com 24 GB de memória e boa placa | Gemma 4 12B (QAT, Q4) | 7,4 GB | [google/gemma-4-12B-it-qat-q4_0-gguf](https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf) e o acelerador [ysong21/…-assistant-MTP](https://huggingface.co/ysong21/gemma-4-12B-it-qat-assistant-MTP-Q4_0-GGUF) | [Apache-2.0](https://ai.google.dev/gemma/docs/gemma_4_license) |
| Legendas: ouvir | Nemotron 3.5 ASR Streaming 0.6B (ONNX) | 682 MB | [csukuangfj2/sherpa-onnx-nemotron-3.5-…](https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-160ms-int8-2026-06-11), de [NVIDIA](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b) | [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |
| Legendas: traduzir do inglês | OPUS-MT big en→pt (ONNX) | 352 MB | [Torick63/opus-mt-en-pt-onnx-int8](https://huggingface.co/Torick63/opus-mt-en-pt-onnx-int8), de [Helsinki-NLP](https://huggingface.co/Helsinki-NLP/opus-mt-tc-big-en-pt) | CC-BY-4.0 (o original) |
| Legendas: traduzir do espanhol e parentes | OPUS-MT big itc→itc (ONNX) | 452 MB | [TigreGotico/opus-mt-tc-big-itc-itc-onnx](https://huggingface.co/TigreGotico/opus-mt-tc-big-itc-itc-onnx), de [Helsinki-NLP](https://huggingface.co/Helsinki-NLP/opus-mt-tc-big-itc-itc) | CC-BY-4.0 |

Licenças conferidas nas páginas dos modelos em 14/12/2026. Elas podem mudar: antes de
redistribuir um modelo ou usá-lo num produto, confira a página de origem.

**Créditos pedidos pelas licenças CC-BY-4.0:** OPUS-MT, de Jörg Tiedemann e do grupo Helsinki-NLP, da
Universidade de Helsinque, convertido para ONNX de 8 bits por Torick63 e TigreGotico.

## Voz local da interpretação

O código sabe usar o [Pocket TTS](https://huggingface.co/kyutai/pocket-tts), da Kyutai (CC-BY-4.0), no
lugar da ElevenLabs, mas o app **ainda não baixa** esse modelo. Sem ele e sem a ElevenLabs, a
interpretação usa as vozes instaladas no Windows.

## Onde ficam e como apagar

Em `%LOCALAPPDATA%\Entrelinhas\models`. Para apagar, use Configurações › Modelos de fala, IA e Ao
vivo, ou apague a pasta com o app fechado. Baixar um modelo envia ao Hugging Face só o que qualquer
download envia (seu endereço IP e o arquivo pedido); nenhuma gravação nem texto.
