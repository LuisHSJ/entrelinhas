<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo/svg/entrelinhas-logo-escuro-tagline.svg">
  <img src="assets/brand/logo/svg/entrelinhas-logo-claro-tagline.svg" alt="Entrelinhas: ouve, transcreve e traduz" width="380">
</picture>

**Fale, e o texto aparece. Reúna-se, e a ata fica pronta.**<br>
Ditado, atas e legendas ao vivo para Windows, em português, sem sair do seu computador.

[![Testes](https://github.com/LuisHSJ/entrelinhas/actions/workflows/tests.yml/badge.svg)](https://github.com/LuisHSJ/entrelinhas/actions/workflows/tests.yml)
[![Licença: MIT](https://img.shields.io/badge/licença-MIT-1E1E1E)](LICENSE)
![Windows 10 e 11](https://img.shields.io/badge/Windows-10%20e%2011-1E1E1E)

[Instalar](#instalar) · [O que ele faz](#o-que-ele-faz) · [Privacidade](#privacidade) · [Compilar](#compilar) · [Contribuir](CONTRIBUTING.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/imagens/inicio-escuro.png">
  <img src="docs/imagens/inicio-claro.png" alt="Tela inicial: próximas reuniões da agenda, reuniões gravadas e ditados do dia">
</picture>

</div>

## Por que usar

- **Funciona sem internet.** Os modelos de IA rodam no seu PC. Depois de baixá-los, dá para ditar,
  gravar reuniões, gerar atas e ver legendas com a rede desligada.
- **Sem conta e sem assinatura.** Não há cadastro, servidor do projeto nem limite de uso.
- **A nuvem é escolha sua.** Se quiser, conecte a sua chave do Claude, da OpenAI, do Gemini ou do
  Soniox. Um botão desliga tudo isso de uma vez.
- **Feito em português.** A interface, as atas e as correções do texto foram pensadas para o português
  do Brasil.

## O que ele faz

### Ditado em qualquer programa

Segure uma tecla (o Alt direito, por padrão) ou um botão extra do mouse, fale e solte: o texto aparece onde está o cursor, já
pontuado. O app tira os "hum", escreve números e datas do jeito certo e aprende as palavras do seu
dicionário. Diga "nova linha" ou "novo parágrafo" para quebrar o texto. Com outro atalho, a fala vira um **memo**, guardado no app em vez de colado.

### Reuniões com ata

Grava o seu microfone e o som da chamada no Meet, no Teams, no Zoom e em outros apps, sem colocar um
robô na reunião. No fim, transcreve, separa quem falou e escreve a ata.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/imagens/ata-escuro.png">
  <img src="docs/imagens/ata-claro.png" alt="Ata de uma reunião com resumo, decisões, pontos em aberto e tarefas, cada tarefa com o momento da fala">
</picture>

- Resumo, decisões e tarefas, com o momento da gravação em que cada tarefa foi combinada.
- Onze modelos de ata prontos (projeto, cliente, conversa 1:1, aula, assembleia…), escolhidos pelo
  título da reunião ou por você, e os que você criar.
- **Pergunte à reunião:** "o que ficou combinado sobre o prazo?".
- Organização por projeto, empresa e pessoa, com busca em tudo.
- Exporta a ata em PDF, Word e Markdown, com ou sem a transcrição. Também transcreve áudios que você
  já tem (MP3, M4A, WAV, OGG, FLAC).

### Legendas ao vivo

Uma barra por cima das janelas mostra, em português, o que toca no computador: uma reunião, uma aula,
um vídeo. No próprio PC, ela traduz do inglês, do espanhol e de línguas próximas.

<div align="center">
  <img src="docs/imagens/legendas.png" alt="Barra de legendas em português, com as últimas palavras mais apagadas enquanto ainda podem mudar" width="760">
</div>

### E mais

- **Interpretação:** fale em português e a reunião ouve em outro idioma. É o único recurso que
  depende da nuvem.
- **Comandos de voz:** mande um pedido falado para um agente de IA ou para um webhook seu.
- **Acervo para outros apps:** por MCP, o Claude, o Cursor e outros podem consultar o que você gravou.
  Vem desligado.

## Local ou na nuvem

Cada recurso tem uma opção que roda no seu PC, menos a interpretação:

| Recurso | Neste computador | Na nuvem, se você quiser |
|---|---|---|
| Ditado | Cohere Transcribe 2 | – |
| Transcrição de reuniões | Cohere Transcribe 2 | Soniox, enquanto a reunião acontece |
| Quem falou | Nemotron 3 | Soniox |
| Atas e perguntas | Gemma 4, ou o seu Ollama ou LM Studio | Claude, OpenAI, Gemini, OpenRouter |
| Legendas ao vivo | Nemotron 3.5 e OPUS-MT | Soniox |
| Interpretação | – | Soniox e ElevenLabs |

A origem, o tamanho e a licença de cada modelo estão em [docs/modelos.md](docs/modelos.md).

## Privacidade

O **modo 100% local** desliga tudo o que leva o que você fala, ouve ou escreve para a internet, e
mostra o que falta baixar para cada recurso funcionar aqui. Ele aparece nas boas-vindas e em
Configurações › Privacidade.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/imagens/modo-local-escuro.png">
  <img src="docs/imagens/modo-local-claro.png" alt="Modo 100% local ligado, com a lista dos modelos prontos e dos que falta baixar">
</picture>

O que cada serviço recebe, o que fica guardado no PC e como apagar está em
[docs/privacidade.md](docs/privacidade.md). Vale ler antes de gravar outras pessoas.

## Instalar

1. Baixe o instalador na página de [Releases](https://github.com/LuisHSJ/entrelinhas/releases).
2. Abra o arquivo. O programa não tem assinatura digital, então o Windows pode mostrar um aviso: confira
   se o SHA-256 é o publicado junto e, se for, escolha **Mais informações › Executar assim mesmo**.
3. Siga as boas-vindas: elas escolhem os modelos para o seu PC, e o app os baixa.

**De que computador precisa**

| | Mínimo | Recomendado |
|---|---|---|
| Windows | 10 (1809), 64 bits | 11, 64 bits |
| Memória | 12 GB para as atas locais | 24 GB |
| Placa de vídeo | Não precisa | Dedicada: tudo fica bem mais rápido |
| Espaço para os modelos | Uns 8 GB | Uns 12 GB |

Dá para baixar só o que for usar: o ditado sozinho ocupa 0,5 GB. Num notebook de 2024, sem usar a placa
de vídeo, a ata de uma reunião de 48 minutos levou 7 minutos.

## Limites conhecidos

- Só existe para Windows, e a interface só em português.
- Sem a nuvem, a transcrição da reunião sai quando ela termina, não durante.
- As legendas locais traduzem só para o português, e expressões em inglês às vezes saem ao pé da letra.
- IA erra. Confira a ata antes de mandar para alguém.

## Compilar

Precisa de [Rust](https://rustup.rs) (MSVC), [Node.js](https://nodejs.org) e das ferramentas de
compilação C++ do Visual Studio. A partir da pasta do projeto:

```powershell
npm ci --prefix WebUI
Windows\scripts\build_windows.ps1
```

O script monta a interface e o app, roda os testes da interface e baixa os dois motores que vêm
prontos: o da transcrição e o da IA das atas. O programa completo fica em
`Windows\dist\Entrelinhas`. Para gerar o instalador, use `Windows\scripts\package_windows.ps1`, que
precisa do [Inno Setup 6](https://jrsoftware.org/isinfo.php).

<details>
<summary><b>Como o projeto é organizado</b></summary>
<br>

| Pasta | O que tem |
|---|---|
| `Windows/` | O app, em Rust: áudio, modelos, reuniões, legendas e banco de dados (SQLite) |
| `WebUI/` | A interface, em React e TypeScript, mostrada numa janela WebView2 |
| `docs/` | Modelos de IA, privacidade e as imagens desta página |
| `assets/brand/` | A marca |

Para mexer só na interface, `npm run dev` em `WebUI` abre tudo no navegador com dados inventados, sem
compilar o app.

</details>

## Contribuir

Erros, ideias e código são bem-vindos: comece pelo [CONTRIBUTING.md](CONTRIBUTING.md). Para falhas de
segurança ou de privacidade, siga o [SECURITY.md](SECURITY.md) em vez de abrir uma issue.

## Créditos e licença

O Entrelinhas é construído sobre o
[Resonant Community](https://github.com/tohmsc/resonant-community), da Resonance Technologies. A
primeira versão do projeto nasceu do [Cicada](https://github.com/wquguru/cicada), de wquguru, e
partes da interpretação ainda vêm dele. O app também usa
[llama.cpp](https://github.com/ggml-org/llama.cpp),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) e
[ONNX Runtime](https://github.com/microsoft/onnxruntime), entre outros. A lista está em
[NOTICE](NOTICE).

O código está sob a licença [MIT](LICENSE). O nome, o logo e o ícone não entram nela, e cada modelo de
IA tem a [própria licença](docs/modelos.md).

<p align="center"><sub>Entrelinhas · O que é dito, escrito.</sub></p>
