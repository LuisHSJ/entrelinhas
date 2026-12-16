# Privacidade e dados

O Entrelinhas não tem conta nem servidor próprio. O que ele grava e escreve fica no seu computador,
e só sai para os serviços que você configurar. Este documento diz o que fica guardado, o que sai e
como apagar.

## Modo 100% local

Em Configurações › Privacidade (ou nas boas-vindas), "Só neste computador" desliga tudo o que leva
o que você fala, ouve ou escreve para a internet: Soniox, ElevenLabs, as IAs na nuvem e os apps de
IA, os webhooks para fora, a tradução pelo Google e a busca automática de atualizações. Ditado,
reuniões, atas, perguntas e legendas continuam, com os modelos daqui. A interpretação para.

Com o modo ligado, o app ainda usa a internet só quando você pede: para baixar um modelo, ou ao
clicar para procurar atualizações.

## O que sai do computador, e quando

| Para onde | O que vai | Quando |
|---|---|---|
| Hugging Face | O pedido do arquivo | Você baixa um modelo |
| GitHub | O pedido da versão mais recente | Uma vez por dia, com a busca automática ligada (vem ligada) |
| Soniox | O áudio da reunião, do PC ou da sua voz | Legendas, interpretação e reuniões ao vivo, com a sua chave. Reuniões ao vivo vêm ligadas: ao salvar a chave, elas também passam a usar o Soniox |
| ElevenLabs | O texto a ser falado | Interpretação, com a sua chave |
| Google Tradutor | O texto das legendas, e na interpretação o que o Soniox não traduziu | Legendas pela nuvem, quando falta o modelo local de tradução; interpretação |
| Anthropic, OpenAI, Gemini, Groq, OpenRouter ou outro endereço seu | A transcrição e as notas, ou o texto a melhorar | Atas, perguntas e revisão de texto, quando você escolhe essa IA |
| Claude Code, Codex ou Gemini CLI | A transcrição e as notas | No modo automático, se um deles estiver instalado e você não tiver salvo uma chave |
| Seus webhooks | A reunião ou o comando | Só se você criar um |
| VB-Audio | O pedido do arquivo | Você pede para instalar o microfone virtual |

O que cada serviço faz com o que recebe está na política dele.

**Telemetria:** nenhuma. O módulo de estatísticas de uso (PostHog) herdado do Resonant foi tirado
na 1.2.0: o app não manda nada sobre como é usado.

## O que fica guardado

Em `%LOCALAPPDATA%\Entrelinhas`:

| Pasta ou arquivo | O que tem |
|---|---|
| `db\` | Ditados, memos, reuniões, transcrições, atas e o contexto da tela |
| `archive\` | As mesmas notas em Markdown |
| `audio\` | As gravações. Guardar vem ligado; dá para desligar em Privacidade |
| `voiceprints\` | As vozes que você ensinou o app a reconhecer |
| `models\` | Os modelos baixados |
| `secrets\` | As chaves, cifradas pelo Windows (DPAPI) para o seu usuário |
| `logs\` | Registro técnico, para investigar erros |
| `settings.json` | As configurações |

Em `%USERPROFILE%\.entrelinhas` ficam a porta e a senha da API local.

O banco, as notas e as gravações **não são cifrados**: quem entra com o seu usuário do Windows
consegue ler. Se o computador sai de casa, ligue a criptografia do disco (BitLocker).

## O que ele lê dos outros apps

Os dois ficam só no computador e se ligam ou desligam em Configurações › Privacidade:

- **Contexto do app** (vem ligado): ao ditar, lê o nome do app, o título da janela, o texto
  selecionado e o começo do campo em que você dita (até 2.048 caracteres), para acertar o formato
  do texto. Campos de senha nunca são lidos.
- **Contexto da tela** (vem desligado): a cada minuto, anota o app em uso, o título da janela e o
  endereço, quando ele aparece no título. Não tira foto da tela nem lê o conteúdo.

Gerenciadores de senha (1Password, Bitwarden, KeePass, LastPass) ficam de fora, e você pode
acrescentar outros apps à lista (vale para os dois).

O texto colado pelo ditado passa pela área de transferência só pelo tempo de colar. Ele é marcado
para não entrar no histórico do Windows (Win+V) nem na área de transferência na nuvem da conta
Microsoft. O que o Entrelinhas copia de propósito ("Copiar") fica no histórico, mas também não vai
para a nuvem.

Quando uma IA na nuvem revisa o ditado, ela recebe o texto, o nome do app e as palavras do seu
dicionário. Um comando de voz enviado a um webhook seu pode levar também o título da janela e o
texto selecionado.

## Acesso por outros programas

A API local e o MCP, que deixam outros programas consultarem o acervo, vêm desligados. A API só
atende neste computador (`127.0.0.1`) e exige senha. Um assistente ligado pelo MCP recebe o que
consultar: se ele roda na nuvem, o conteúdo vai para lá.

## Apagar

- **Excluir um item** apaga também a gravação e a nota em Markdown.
- **Tempo de histórico:** ao abrir e depois uma vez por dia, o app apaga os itens com mais de 90
  dias, com a gravação e a nota. Dá para mudar o prazo, ou guardar para sempre, em Privacidade; um
  prazo novo vale em poucos minutos.
- **Apagar dados locais:** em Privacidade, remove ditados, memos, reuniões, gravações, notas em
  Markdown e vozes, e também o vocabulário, os links, as pastas, as regras de organização e o que
  o app aprendeu do seu jeito de escrever. As configurações e as chaves ficam.
- O que é apagado é sobrescrito no arquivo do banco, não só marcado como livre.
- Um áudio seu que você importou nunca é apagado: o app só remove as gravações que ele mesmo fez.
- **O que não vira item não fica:** o áudio de um comando de voz, ou de um ditado cancelado, vazio
  ou que falhou, é apagado na hora.
- **Gravações sem item:** as versões de teste, anteriores à 1.0.0, deixavam esses áudios, e os de
  itens excluídos, em `audio\`. Se houver algum, Privacidade mostra quantos são e quanto ocupam, com
  um botão para limpar só eles.
- **Desinstalar** pergunta se deve apagar os modelos baixados (vários GB, que podem ser baixados de
  novo). Suas reuniões, ditados e anotações ficam. Para apagar tudo, remova depois as duas pastas
  citadas acima.

## Gravar outras pessoas

A lei e as regras da empresa podem exigir aviso ou autorização para gravar e transcrever uma
conversa, e isso é responsabilidade de quem grava. Avise antes de começar.
