# Prueba el instalador en un Windows de verdad. BORRA la configuración de CaronteSync de ese equipo:
# es para máquinas de prueba, no para un servidor en uso.
param([Parameter(Mandatory)] [string] $Instalador)
$ErrorActionPreference = 'Stop'
$Instalador = (Resolve-Path $Instalador).Path
$datos = 'C:\ProgramData\CaronteSync'
$exe = 'C:\Program Files\CaronteSync\caronte-servicio.exe'
$fallos = 0

function Anotar($nombre, $bien, $detalle) {
    $d = ("$detalle" -replace '\s+', ' ').Trim()
    if ($bien) { "::notice title=bien: $nombre::$d" } else { $script:fallos++; "::error title=MAL: $nombre::$d" }
}
function Instalar { (Start-Process $Instalador -ArgumentList '/S' -Wait -PassThru).ExitCode }
function Orden { $s = & $exe @args 2>&1 | Out-String; [pscustomobject]@{ Codigo = $LASTEXITCODE; Texto = $s } }
function Vivo { $s = Get-Service CaronteSync2 -ErrorAction SilentlyContinue; if ($s) { "$($s.Status)" } else { 'no existe' } }

# 1. Primera instalación
$c = Instalar
Anotar 'instala' ($c -eq 0 -and (Vivo) -eq 'Running') "código $c, servicio $(Vivo)"
$e = Orden estado
Anotar 'responde' ($e.Codigo -eq 0) $e.Texto

# 2. Una tarea de verdad, con un archivo abierto en exclusiva por otro programa
mkdir C:\Origen -Force | Out-Null
1..500 | ForEach-Object { "archivo $_ ñandú" * 50 | Out-File "C:\Origen\Año $_.txt" }
'libro abierto' | Out-File C:\Origen\libro.xlsx
Stop-Service CaronteSync2
@{ tareas = @(@{ id = 't1'; nombre = 'Prueba'; activa = $true; origen = 'C:\Origen'; clave = 'una-clave-1'
     destinos = @(@{ tipo = 'Ruta'; id = 'd1'; ruta = 'C:\Destino' }); horario = @{ tipo = 'Horas'; cada = 24 } }) } |
    ConvertTo-Json -Depth 9 | ForEach-Object { [IO.File]::WriteAllText("$datos\config.json", $_) }
Start-Service CaronteSync2
Start-Sleep 2
$tomado = [IO.File]::Open('C:\Origen\libro.xlsx', 'Open', 'ReadWrite', 'None')
$r = Orden copiar Prueba
$tomado.Close()
Anotar 'copia con un archivo en uso' ($r.Codigo -eq 0) $r.Texto
$zip = (Get-ChildItem C:\Destino -Filter *.zip | Select-Object -Last 1).FullName
$l = 7z l '-puna-clave-1' $zip | Out-String
Anotar 'el archivo en uso está en la copia (instantánea)' ($r.Texto -match 'Correcta' -and $l -match 'libro.xlsx') (Get-Content "$datos\registro.log" -Tail 4 | Out-String)

# 3. Reinstalar encima
$c = Instalar
$e = Orden estado
Anotar 'reinstala y conserva la tarea' ($c -eq 0 -and (Vivo) -eq 'Running' -and $e.Texto -match 'Prueba') "código $c, $(Vivo). $($e.Texto)"

# 4. El daño de la 2.0.2: archivos sin permisos y el servicio que no arranca
Stop-Service CaronteSync2
icacls $datos /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' /T /C /Q | Out-Null
Start-Service CaronteSync2 -ErrorAction SilentlyContinue
Start-Sleep 4
Anotar 'se reproduce la falla de la 2.0.2' ((Vivo) -ne 'Running') "servicio $(Vivo)"
$c = Instalar
$e = Orden estado
Anotar 'la 2.0.3 la repara y conserva la tarea' ($c -eq 0 -and (Vivo) -eq 'Running' -and $e.Texto -match 'Prueba') "código $c, $(Vivo). $($e.Texto)"
$r = Orden copiar Prueba
Anotar 'vuelve a copiar' ($r.Codigo -eq 0) $r.Texto

# 5. Los datos quedan solo para el sistema y los administradores
$acl = (icacls "$datos\config.json" | Out-String)
Anotar 'permisos' ($acl -match 'SYSTEM' -and $acl -match 'Administrators' -and $acl -notmatch 'Users') $acl

# 6. Con la configuración rota, el error se explica
Stop-Service CaronteSync2
$buena = [IO.File]::ReadAllText("$datos\config.json")
[IO.File]::WriteAllText("$datos\config.json", '{ roto')
$r = Orden instalar
Anotar 'explica por qué no arranca' ($r.Codigo -ne 0 -and $r.Texto -match 'config.json') $r.Texto
[IO.File]::WriteAllText("$datos\config.json", $buena)
$r = Orden instalar
Anotar 'arranca al corregirla' ($r.Codigo -eq 0) $r.Texto

# 7. La ventana abre y no gasta procesador quieta
$v = Start-Process 'C:\Program Files\CaronteSync\CaronteSync.exe' -PassThru
Start-Sleep 8
$v.Refresh()
if ($v.HasExited) { Anotar 'la ventana abre' $false "se cerró con el código $($v.ExitCode)" }
else {
    $a = $v.TotalProcessorTime.TotalSeconds; Start-Sleep 10; $v.Refresh()
    $uso = ($v.TotalProcessorTime.TotalSeconds - $a) * 10
    Anotar 'la ventana abre y descansa' ($uso -lt 10) ("{0:N1} % de un núcleo, {1:N0} MB" -f $uso, ($v.WorkingSet64 / 1MB))
    Stop-Process $v
}

# 8. Desinstalar. Se comparan las copias de justo antes: la limpieza pudo borrar las anteriores.
$copias = (Get-ChildItem C:\Destino -Filter *.zip).Name -join ', '
Start-Process 'C:\Program Files\CaronteSync\desinstalar.exe' -ArgumentList '/S' -Wait
Start-Sleep 6
Anotar 'desinstala: quita el servicio' ((Vivo) -eq 'no existe') "servicio $(Vivo)"
$quedan = (Get-ChildItem 'C:\Program Files\CaronteSync' -Recurse -ErrorAction SilentlyContinue).FullName -join ', '
Anotar 'desinstala: quita el programa' (-not (Test-Path $exe)) "quedan: $quedan"
Anotar 'desinstala: conserva la configuración' (Test-Path "$datos\config.json") ((Get-ChildItem $datos -ErrorAction SilentlyContinue).Name -join ', ')
$despues = (Get-ChildItem C:\Destino -Filter *.zip).Name -join ', '
Anotar 'desinstala: no toca las copias' ($copias -and $despues -eq $copias) "antes: $copias. después: $despues"
$c = Instalar
Anotar 'se puede volver a instalar enseguida' ($c -eq 0 -and (Vivo) -eq 'Running') "código $c, $(Vivo)"
exit $fallos
