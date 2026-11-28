# LiteGif

Aplicativo desktop leve, gratuito e 100% offline para gravar a tela, fazer cortes, adicionar anotacoes simples e gerar arquivos GIF realmente leves (Windows x64 e macOS ARM64/Intel).

## Requisitos

- Python 3.12+ (com Tkinter incluso — no macOS, use o instalador oficial do python.org Universal2).

## Como instalar e rodar

```powershell
# Criar ambiente virtual (.venv) e instalar dependencias
python scripts/setup_env.py

# Executar o LiteGif
python scripts/run_venv.py -m litegif
```

## Qualidade, testes e build

```powershell
# Lint
python scripts/run_venv.py -m ruff check src tests scripts

# Testes automatizados
python scripts/run_venv.py -m pytest -q

# Verificacao de build (portao de qualidade)
python scripts/run_venv.py scripts/build_check.py
```

## Empacotamento nativo (Release)

```powershell
python scripts/run_venv.py -m pip install -e ".[packaging]"
python scripts/run_venv.py scripts/build_bundle.py
```

- No **Windows x64**, gera `dist/LiteGif/LiteGif.exe`.
- No **macOS (ARM64 / Intel x86_64)**, execute o mesmo comando na respectiva arquitetura macOS para gerar `dist/LiteGif.app`.

## Documentacao

- [Visao do produto](docs/visao.md)
- [Requisitos](docs/requisitos.md)
- [Arquitetura](docs/arquitetura.md)
- [Decisoes de arquitetura (ADRs)](docs/decisoes/README.md)
