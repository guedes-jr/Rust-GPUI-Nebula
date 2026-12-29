# Escrever e formatar

## Blocos

Cada parágrafo, título, imagem ou código é um bloco.

| Para | Faça |
|---|---|
| Escolher o tipo de bloco | Digite `/` |
| Criar um título | `#`, `##` ou `###` e espaço |
| Criar uma lista | `-` e espaço, ou `1.` e espaço |
| Criar um checklist | `[]` e espaço, ou `/checklist`; `Enter` cria o próximo item |
| Criar um bloco de código | Três crases |
| Escrever depois de um código, tabela ou imagem | Clique no espaço vazio abaixo, ou `⌘Enter` (`Ctrl+Enter`) dentro do código |
| Mover um bloco | Arraste a alça ⋮⋮ à esquerda dele |
| Pôr dois blocos lado a lado | Arraste um para a borda direita do outro. Eles usam também o espaço vazio dos lados da página |
| Selecionar o bloco | `Esc` |

## Texto

Selecione um trecho para abrir a barra de negrito, itálico, código, tachado, link e **IA**. Colar um texto em Markdown já cria os blocos certos.

## Imagens e arquivos

Cole um print, ou arraste o arquivo para a página. Arraste a borda da imagem para mudar o tamanho.

## Esconder uma seção

Digite `/recolhível` e escolha a lista ou um título em três tamanhos. O que ficar indentado abaixo dele some ao clicar no triângulo.

## Sumário

Digite `/sumário` para listar os títulos da página. Ele se atualiza sozinho, e clicar num título leva até ele.

## Checklists

Duas ou mais tarefas seguidas mostram o progresso acima da primeira, como "3 de 8".

## Destaques

Digite `/dica`, `/aviso`, `/perigo`, `/informação` ou `/destaque`. Para trocar o tipo depois, clique no ícone do destaque.

## Tabelas

Digite `/tabela`. `Tab` anda entre as células, e `Enter` na última linha cria outra. Quadros, calendários e gráficos também são tabelas: veja [Tabelas, quadros e gráficos](docs:tabelas).

## Diagramas

1. Digite `/diagrama` e escolha um modelo: fluxograma, sequência, banco de dados, classes, estados, cronograma ou mapa mental.
2. Edite o código do exemplo: o desenho embaixo se atualiza sozinho.

```mermaid
flowchart LR
    A[Pedido] --> B{Aprovado?}
    B -->|Sim| C[Publica]
    B -->|Não| D[Revisa]
```

### Mudar o fluxograma pelo desenho

1. Embaixo do desenho, clique em **✎ Editar no desenho**.
2. Clique num passo para mudar o texto e a forma, criar o próximo passo ou apagar.
3. Para ligar dois passos, arraste um até o outro.
4. Clique no círculo de uma ligação para escrever nela, inverter, trocar a linha ou apagar.

As setas `→ ↓ ← ↑` mudam o sentido do fluxograma. As posições são calculadas sozinhas. Fluxogramas com grupos, estilos ou comentários só mudam pelo código.

### Pelo código

A linguagem é o Mermaid ([referência em inglês](https://mermaid.js.org/intro/)). Se a [IA](docs:ia) estiver conectada, peça o diagrama com as suas palavras.
