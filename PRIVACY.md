# Política de Privacidade do Nebula

Última atualização: 23 de dezembro de 2026

O Nebula é um aplicativo de anotações para macOS e Linux, de código aberto. Ele
não tem servidor próprio, anúncios nem telemetria: os desenvolvedores não
recebem as suas páginas nem os seus dados.

## O que fica no seu computador

Páginas, imagens, anexos, histórico, configurações e backups locais ficam no seu
computador. O acesso à conta Google e as chaves de API ficam no chaveiro do
sistema.

## Conta Google (opcional)

Se você entrar com o Google, o Nebula pede apenas a permissão `drive.file`, que
dá acesso somente aos arquivos do Drive criados pelo próprio app ou abertos com
ele. O Nebula usa esse acesso para:

- **Sincronizar** suas páginas entre os seus computadores;
- **Enviar backups** ao seu Drive, se você ligar essa opção;
- **Compartilhar** uma cópia de leitura de uma página, quando você pedir, com o
  e-mail que você indicar ou com qualquer pessoa que tenha o link.

O app também lê o e-mail da conta, para mostrar qual está conectada. Ele fica
guardado só no seu computador.

Os dados vão direto do seu computador para o Google. Os desenvolvedores não têm
acesso a eles, não os vendem e não os usam para publicidade nem para treinar
modelos de IA.

O uso, pelo Nebula, das informações recebidas das APIs do Google segue a
[Política de Dados do Usuário dos Serviços de API do Google](https://developers.google.com/terms/api-services-user-data-policy),
incluindo os requisitos de Uso Limitado.

## Outros serviços

- **IA (opcional):** quando você usa um recurso de IA, o texto necessário é
  enviado ao serviço que você escolheu (Anthropic, OpenAI ou Google), com a sua
  conta ou chave. O app mostra antes o que será enviado e para onde. Isso pode
  incluir páginas que você sincroniza pelo Drive.
- **Unsplash (opcional):** se você conectar uma chave e buscar capas, o Unsplash
  recebe a busca, e as imagens são carregadas dos servidores dele.
- **GitHub:** o app consulta o GitHub para saber se há uma versão nova e baixá-la.
  A verificação automática pode ser desligada nas configurações.
- **Imagens da internet:** se uma página usar uma imagem por link, o site dela
  pode receber o pedido.

Como em qualquer acesso à internet, esses serviços recebem o seu endereço IP e
seguem as próprias políticas de privacidade.

## Como sair e apagar os dados

- **Sair da conta**, em Configurações → Conexões, apaga o acesso do seu
  computador e pede ao Google que o cancele. Você também pode cancelá-lo em
  [myaccount.google.com/permissions](https://myaccount.google.com/permissions).
- Sair não apaga os arquivos do Drive. Para isso, apague a pasta **Nebula** no
  seu Drive.
- **Parar de compartilhar** apaga a cópia compartilhada.
- Para apagar os dados locais, apague a pasta de dados do Nebula no computador.

## Mudanças e contato

Mudanças nesta política são publicadas nesta página, com a data atualizada.
Dúvidas: [abra uma issue](https://github.com/guedes-jr/Rust-GPUI-Nebula/issues)
(ela é pública, então não inclua dados pessoais).
