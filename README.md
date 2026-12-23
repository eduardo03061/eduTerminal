# EduTerminal

Terminal para Windows y macOS con pestañas y un panel que muestra cuánto llevas gastado en Claude, Gemini, Cursor y OpenAI. Está hecha en Rust con [egui](https://github.com/emilk/egui).

- Cada comando sale en su propia tarjeta, con su código de salida y su duración.
- Admite colores y programas a pantalla completa, como Claude Code.
- Escribe `#` y una pregunta para consultar a la IA activa.
- `cls` o `clear` limpian la pestaña.

## Instalar

Necesitas [Rust](https://rustup.rs) 1.87 o posterior.

```sh
git clone https://github.com/eduardo03061/eduTerminal.git
cd eduTerminal
cargo run --release
```

Está probada en Windows 11 (PowerShell) y en macOS (bash, sin cargar tu `.zshrc` ni tu `.bash_profile`). El código incluye soporte para Linux, pero nadie lo ha probado.

### Instalador para Windows

Con [WiX 5](https://wixtoolset.org) y su extensión de interfaz:

```powershell
dotnet tool install -g wix --version 5.0.2
wix extension add -g WixToolset.UI.wixext/5.0.2
.\packaging\build.ps1   # crea target\EduTerminal-<versión>.msi
```

Los avisos que el instalador pide aceptar están en `packaging/avisos.rtf`. El icono se genera con `python packaging/icon.py` (necesita Pillow).

## Uso de cada proveedor

| Proveedor | Qué muestra | Qué necesita |
|---|---|---|
| Claude (Pro o Max) | Porcentaje del plan: 5 horas y semana | Git Bash (solo en Windows), abrir `claude` en una pestaña y enviarle un mensaje |
| Claude (API) | Tokens de los últimos 30 días | `ANTHROPIC_ADMIN_KEY` |
| OpenAI | Tokens de los últimos 30 días | `OPENAI_ADMIN_KEY` |
| Gemini | Solo lo que gastas dentro de EduTerminal | `GEMINI_API_KEY` |
| Cursor | Uso del plan | Tener la sesión iniciada en Cursor |

Para preguntar con `#` hace falta `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` o `GEMINI_API_KEY`. Cursor no admite preguntas.

Puedes poner las claves como variables de entorno o en **☰ → Ajustes de proveedores**. Desde Ajustes se guardan **sin cifrar** en `%APPDATA%\eduterminal\config.toml` o, en macOS, en `~/Library/Application Support/eduterminal/config.toml`.

El uso de Cursor se lee con tu sesión local y una API sin documentar, así que puede dejar de funcionar.

Dentro de EduTerminal, `claude` usa un `statusLine` propio para leer el plan, que reemplaza al tuyo si tienes uno.

## Atajos

| Atajo | Acción |
|---|---|
| `↑` `↓` | Recorrer los comandos de esta sesión |
| `Tab` `Shift+Tab` | Completar archivos y carpetas (`Esc` y luego `Tab` pasa a los botones) |
| `Ctrl+C` | Copiar la selección; si no hay, interrumpir el programa |
| `Ctrl+V` | Pegar |
| `Ctrl+T` | Nueva pestaña |
| `Ctrl+W` | Cerrar pestaña |
| `Ctrl+B` | Mostrar u ocultar el panel |

En macOS, los atajos de la app, copiar y pegar usan `Cmd` en vez de `Ctrl`. `Ctrl+C` siempre interrumpe.

Con un programa activo, `Ctrl+letra` va al programa. Para los atajos de la app, usa `Ctrl+Shift+T`, `W` o `B` (`Cmd+Shift` en macOS).

## Tests

```sh
cargo test
```

## Licencia

[MIT](LICENSE)
