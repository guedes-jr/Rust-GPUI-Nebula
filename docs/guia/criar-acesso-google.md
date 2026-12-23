# Criar o acesso ao Google

Este guia é para **quem compila ou publica o Nebula**. Quem só usa o app não precisa dele: basta [entrar com o Google](docs:conta-google).

O botão "Entrar com o Google" só funciona se o app tiver um cadastro no Google. É gratuito e se faz uma vez.

## 1. Criar o projeto e ativar o Drive

1. Entre no [Google Cloud Console](https://console.cloud.google.com/projectcreate) e crie um projeto, por exemplo "Nebula".
2. Com o projeto selecionado, abra a [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) e clique em **Ativar**.

## 2. Configurar a tela de login

1. Abra **Google Auth Platform → Branding** ([link direto](https://console.cloud.google.com/auth/branding)).
2. Preencha o nome do app e o e-mail de contato.
3. Em **Audience** (Público-alvo), escolha **External** (Externo).
4. Em **Data Access**, adicione o escopo `https://www.googleapis.com/auth/drive.file`.
5. De volta em **Audience**, publique o app para tirá-lo do modo de teste.

> No modo de teste, só entram as contas da lista de testadores, e o login expira a cada 7 dias. O `drive.file` não é um escopo sensível, mas o Google pode pedir uma verificação básica do app.

## 3. Criar o cliente

1. Abra **Google Auth Platform → Clients** ([link direto](https://console.cloud.google.com/auth/clients)) e clique em **Create Client**.
2. Em tipo de aplicativo, escolha **Desktop app** (App para computador).
3. Clique em **Download JSON** na hora: o segredo pode não aparecer de novo.

## 4. Colocar no app

**No seu computador:** guarde o arquivo baixado na pasta de configuração, fora do repositório:

```bash
mkdir -p ~/.config/nebula
mv ~/Downloads/client_secret_*.json ~/.config/nebula/google-oauth.json
chmod 600 ~/.config/nebula/google-oauth.json
```

Pronto: toda compilação nesta máquina já sai com o login. Se o app já tinha sido compilado antes de a pasta existir, rode uma vez `touch crates/nebula-backup/build.rs`.

**Para publicar pelo GitHub:** no repositório, abra **Settings → Secrets and variables → Actions → New repository secret** e crie os dois, com os valores `client_id` e `client_secret` do arquivo:

- `NEBULA_GOOGLE_CLIENT_ID`
- `NEBULA_GOOGLE_CLIENT_SECRET`

Eles valem para as próximas versões publicadas, não para as que já saíram.

Não coloque o arquivo nem esses valores no repositório.
