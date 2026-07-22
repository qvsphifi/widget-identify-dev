# widget identify dev

Aplicación de escritorio para Windows que permite cargar la configuración de un widget de Discord, completar sus datos dinámicos, aplicar la identidad del propietario y publicar el widget.

## Autor

Creado por [@qvsphifi](https://github.com/qvsphifi).

## Seguridad

- El token del bot se mantiene únicamente en memoria.
- La aplicación se comunica directamente con `discord.com`.
- Las conexiones HTTPS se realizan con WinHTTP, el cliente seguro nativo de Windows.
- No existe telemetría, servidor intermediario ni almacenamiento del token.
- El código nunca incluye tokens reales.

## Compilar

Instala Rust estable y ejecuta:

```powershell
cargo build --release
```

El ejecutable se generará en `target/release/widget-identify-dev.exe`.

## Nota sobre la API

La autenticación utiliza la API HTTP oficial de Discord. Los endpoints de configuración y publicación de widgets todavía no aparecen en la documentación pública general de Discord y pueden cambiar durante la evolución del Social SDK.
