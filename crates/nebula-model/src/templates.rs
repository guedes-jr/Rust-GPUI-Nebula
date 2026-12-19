//! Modelos de página para documentação técnica, escritos em Markdown.

use crate::{PageDoc, markdown::parse_markdown};

/// Um modelo de página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: &'static str,
    pub icon: &'static str,
    /// Título da página nova.
    pub title: &'static str,
    pub description: &'static str,
    markdown: &'static str,
}

impl Template {
    /// O conteúdo da página nova.
    pub fn doc(&self) -> PageDoc {
        PageDoc::from_parsed(&parse_markdown(self.markdown))
    }
}

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "README",
        icon: "📘",
        title: "README",
        description: "Visão geral de um projeto: o que é, como instalar e usar",
        markdown: "\
Uma frase sobre o que o projeto faz e para quem.

## Instalação
```bash
git clone https://exemplo.com/projeto.git
cd projeto
```
## Uso
1. Configure as variáveis de ambiente
2. Rode o projeto
```bash
cargo run
```
## Como contribuir
- Abra uma issue antes de mudanças grandes
- Rode os testes antes de enviar
## Licença
",
    },
    Template {
        name: "ADR",
        icon: "🧭",
        title: "ADR-000: Título da decisão",
        description: "Registro de decisão de arquitetura: contexto, decisão e consequências",
        markdown: "\
> 💡 Status: **proposta** · Data: · Decisores:

## Contexto
Qual problema precisamos resolver e quais forças estão em jogo.
## Decisão
O que decidimos fazer.
## Alternativas consideradas
- **Opção A**: prós e contras
- **Opção B**: prós e contras
## Consequências
- [ ] O que fica mais fácil
- [ ] O que fica mais difícil
",
    },
    Template {
        name: "Runbook",
        icon: "🛠️",
        title: "Runbook: nome do procedimento",
        description: "Passo a passo para operar ou resolver um incidente",
        markdown: "\
> 💡 Quando usar: descreva o sintoma ou o alerta que leva até aqui.

## Pré-requisitos
- [ ] Acesso ao ambiente
- [ ] Ferramentas instaladas
## Diagnóstico
1. Verifique o estado do serviço
```bash
systemctl status servico
```
2. Confira os logs recentes
## Correção
1. Passo da correção
## Verificação
- O alerta parou
- As métricas voltaram ao normal
## Escalonamento
Quem chamar se nada disso resolver.
",
    },
    Template {
        name: "Guia de API",
        icon: "📡",
        title: "API: nome do recurso",
        description: "Referência de um endpoint: autenticação, requisição e respostas",
        markdown: "\
Uma frase sobre o que este recurso faz.

## Autenticação
Envie o token no cabeçalho `Authorization: Bearer <token>`.
## Requisição
```bash
curl -X GET https://api.exemplo.com/v1/recurso \\
  -H \"Authorization: Bearer $TOKEN\"
```
## Resposta
```json
{
  \"id\": \"123\",
  \"nome\": \"exemplo\"
}
```
## Erros
- `401`: token ausente ou inválido
- `404`: recurso não encontrado
",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockKind;

    #[test]
    fn templates_have_structure() {
        for template in TEMPLATES {
            let blocks = template.doc().blocks();
            assert!(blocks.len() >= 5, "{}", template.name);
            assert!(
                blocks.iter().any(|block| block.kind == BlockKind::Heading2),
                "{}",
                template.name
            );
        }
        let api = TEMPLATES[3].doc().blocks();
        assert!(
            api.iter()
                .any(|block| block.kind == BlockKind::Code && block.lang == "json")
        );
    }
}
