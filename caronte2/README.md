# CaronteSync 2

Copias de seguridad de carpetas a discos externos, otras carpetas, carpetas de red, Dropbox y
Google Drive. Cada tarea tiene su propia carpeta, sus destinos y su horario.

- **Funciona en** Windows 10, Windows 11 y Windows Server 2016 o posterior, de 64 bits.
- **Para Windows Server 2003** siga usando [CaronteSync 1.x](../README.md). No comparten archivos:
  pueden convivir en la misma red.

## Instalar

1. Ejecute `CaronteSync-2.0.3-instalador.exe` como administrador. Windows puede avisar que el
   editor es desconocido, porque el instalador no está firmado: *Más información → Ejecutar de
   todas formas*.
2. Al terminar se abre la ventana. Pulse **Nueva tarea**.

Para actualizar, ejecute el instalador nuevo encima: conserva las tareas, las cuentas y el
historial.

El instalador deja que el usuario que instala maneje CaronteSync. Para otro usuario que no sea
administrador, abra una consola como administrador:

```
"C:\Program Files\CaronteSync\caronte-servicio.exe" permitir EQUIPO\usuario
sc stop CaronteSync2
sc start CaronteSync2
```

Quien pueda manejar CaronteSync puede hacer que el servicio lea y escriba cualquier carpeta del
equipo: autorice solo a personas de confianza.

## Cómo hace una copia

1. **Lista los archivos** de la carpeta, sin los que se pidió no copiar.
2. **Comprime solo lo que cambió** desde la copia anterior (por tamaño y fecha de
   modificación). Lo demás lo pasa ya comprimido de la copia anterior a la nueva. El resultado es
   siempre un archivo completo, que no depende de otros.
3. **Comprueba** el archivo entero: en ZIP lo descomprime y compara cada archivo con la huella
   SHA-256 del original. Si la copia anterior estaba dañada, empieza de cero sin usarla.
4. **La lleva a cada destino** y vuelve a comprobarla ahí: relee el disco, o compara la huella que
   informa la nube. Si un destino falla, los demás siguen.
5. **Borra las copias que sobran** en ese destino, solo después de verificar la nueva. Solo borra
   archivos que hizo CaronteSync, y nunca la última copia.

**Archivos en uso.** Si otro programa tiene un archivo abierto sin compartirlo, se toma una
instantánea del disco (VSS) y se lee de ahí. Si tampoco se puede, se conserva la versión de la
copia anterior y la copia queda *Con avisos*. Para bases de SQL Server, copie los `.bak`, no los
`.mdf`.

**Si algo falla**, reintenta solo los destinos que fallaron a los 15, 30 y 45 minutos. Si el equipo
estaba apagado a la hora de la copia, la hace al encenderse, una sola vez. Si se apaga a mitad de una
copia, la repite al volver.

**Si dos tareas coinciden**, van en fila: la segunda espera y empieza al terminar la primera. No se
pierde ninguna. Si a una tarea le llega su propio turno mientras se copia, se hace una vez más al
terminar.

**Carpetas con miles de archivos pequeños.** El antivirus revisa cada archivo que se abre. Se abren
varios a la vez para que la espera no se sume; aun así, la primera copia es la más lenta. Las
siguientes solo abren lo que cambió.

## Recuperar archivos

En *Historial*, elija una copia y pulse **Abrir la carpeta de la copia**.

| Formato | Sin clave | Con clave |
|---|---|---|
| ZIP | Cualquier Windows, con doble clic | 7-Zip o WinRAR |
| 7z | 7-Zip o WinRAR | 7-Zip o WinRAR |
| RAR | WinRAR o 7-Zip | WinRAR o 7-Zip |

**Anote la clave fuera de este equipo.** Sin ella, nadie puede abrir la copia. En ZIP y RAR la clave
no puede llevar acentos ni ñ, porque otros programas podrían no reconocerla.

Haga una prueba de recuperación de vez en cuando: es la única forma de saber que todo sirve.

## Destinos

- **Disco externo.** Se reconoce por su número de serie, aunque Windows le cambie la letra.
  Conéctelo al crear la tarea. Si falta a la hora de la copia, avisa y copia al conectarlo.
- **Carpeta de red.** El servicio no ve unidades como `Z:`; la ventana las cambia por su ruta
  completa. Escriba un usuario con permiso (`SERVIDOR\usuario`) y pulse *Probar*.
- **Dropbox.** Cree una app en <https://www.dropbox.com/developers/apps> con los permisos
  `files.content.write`, `files.content.read` y `account_info.read`. En *Ajustes → Vincular una cuenta*
  pegue la **App key** (no hace falta el App secret).
- **Google Drive.** En <https://console.cloud.google.com> habilite la API de Google Drive y cree un
  cliente OAuth del tipo **TVs y dispositivos de entrada limitada**. Publique la app: en modo *Prueba*,
  el permiso vence a los 7 días.

Cada copia ocupa su tamaño completo y a la nube se sube entera, aunque haya cambiado poco.

## Avisos

- **Telegram** (*Ajustes*): errores, tareas atrasadas, discos sin conectar, un resumen diario a las
  8:00 y, si quiere, cada copia correcta. Si un día no llega el resumen, revise el servidor.
- **Icono junto al reloj:** un clic muestra el resumen; doble clic abre la ventana. Con el botón derecho
  se puede salir: se cierran la ventana y el icono, pero el servicio sigue copiando. Windows lo esconde
  detrás de la flecha **^**: arrástrelo a la barra para verlo siempre.

## Dónde guarda las cosas

`C:\ProgramData\CaronteSync`, a la que solo entran el sistema y los administradores:

| Archivo | Contenido |
|---|---|
| `config.json` | Tareas, cuentas y ajustes. Las claves van cifradas con DPAPI: solo sirven en este equipo |
| `estado.json`, `manifiestos\` | Qué copias hay en cada destino y qué contiene la última |
| `historial.jsonl` | Historial |
| `registro.log` | Registro detallado |
| `temporal\` | La copia mientras se lleva a los destinos |

*Ajustes → Guardar en un archivo* exporta la configuración sin claves.

## Para desarrollo

Rust, en tres partes: `nucleo` (toda la lógica), `servicio` (el servicio de Windows) y `ventana`
(la interfaz, con [Slint](https://slint.dev), dibujada por software para que funcione sin tarjeta
gráfica y por escritorio remoto). La ventana y el servicio hablan por una tubería con nombre.

```
cargo test -p nucleo                       # pruebas, con una nube falsa; no usan internet
CARONTE_RAR=/ruta/rar cargo test -p nucleo # incluye RAR
CARONTE_DATOS=/tmp/c cargo run -p caronte-servicio -- consola   # servicio en Linux
CARONTE_DATOS=/tmp/c cargo run -p ventana                       # ventana en Linux
instalador/construir.sh                    # instalador para Windows, desde Linux
```

Pruebas en Windows, o en Wine: `cargo xwin test -p nucleo --target x86_64-pc-windows-msvc --no-run`.

Los iconos salen de `ventana/iconos/generar.py`. Incluye 7-Zip (`7za.exe`, LGPL) y la letra Hanken
Grotesk (OFL). Hecho con Slint.
