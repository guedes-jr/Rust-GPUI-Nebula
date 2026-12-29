# Conectar uma IA

Use o programa de IA que você já tem, ou uma chave de API. O Nebula só envia texto quando você pede, e diz para onde vai.

## Com um programa instalado

1. Instale um deles e entre na sua conta, pelo terminal:

| Programa | Instalar | Entrar |
|---|---|---|
| Claude Code | `curl -fsSL https://claude.ai/install.sh \| bash` | `claude` |
| Codex | `npm install -g @openai/codex` | `codex` |
| Antigravity (Gemini) | `curl -fsSL https://antigravity.google/cli/install.sh \| bash` | `agy login` |
| Gemini CLI | `npm install -g @google/gemini-cli` | `gemini` |

2. Feche e abra o Nebula, para ele encontrar o programa.
3. Em [Configurações → Conexões](settings:conexoes), clique no nome do programa.
4. Se aparecer **Conta do Claude Code**, escolha qual conta usar.
5. Clique em **Salvar e testar**. Deve aparecer "Funcionando".

> O Claude Code não funciona no plano gratuito do Claude. O Gemini CLI hoje é para contas do Gemini Code Assist Standard ou Enterprise; nas pessoais, use o Antigravity.

## Com uma chave de API

O uso é cobrado à parte pelo serviço.

1. Em [Conexões](settings:conexoes), clique em **Chave de API** no serviço que quiser.
2. Clique em **Criar uma chave** e copie a chave no site.
3. Cole no Nebula e clique em **Conectar**.

A chave é conferida e fica no chaveiro do sistema, nunca nos seus backups.

## Conversar no chat

Clique no ícone ao lado da busca, ou aperte `⌘J` (`Ctrl+J` no Linux), e peça com as suas palavras. Por exemplo:

- "Transforme esta lista numa tabela com prazo e responsável"
- "Crie uma subpágina com o passo a passo do deploy"
- "Junte as páginas sobre clientes dentro de uma página nova"
- "Quais tarefas ainda estão pendentes nas minhas páginas?"

A IA pode criar, alterar, renomear, mover, favoritar e excluir páginas, e trocar ícone e capa.

- **As mudanças valem na hora.** Clique em **Desfazer** embaixo da resposta para voltar tudo ao que era. Se você editou a página depois, use o [histórico](docs:backup).
- **Páginas excluídas vão para a lixeira.** A IA não apaga nada de vez.
- **O que é enviado:** o seu pedido, a conversa, os títulos das páginas, a página aberta e as outras que a IA precisar ler. Clique no nome da página, embaixo do campo, para não mandar a página aberta.
- `Enter` envia e `Shift+Enter` quebra a linha.

A última conversa fica guardada neste computador até você clicar em **Nova conversa**.

## Pedir sobre um trecho

| Para | Faça |
|---|---|
| Melhorar, resumir ou traduzir um trecho | Selecione o texto → **IA** |
| Escrever do zero | Digite `/ia` |
| Pedir algo sobre a página toda | Botão direito na página → **Pedir à IA…** |
| Entender um código | **IA** no topo do bloco de código |
| Perguntar às suas páginas | `⌘K` → "IA: perguntar às páginas" |
| Arrumar títulos e pastas | `⌘K` → "IA: organizar as páginas" |

Nestes pedidos, nada muda até você aceitar. No texto, a versão anterior fica no [histórico](docs:backup).
