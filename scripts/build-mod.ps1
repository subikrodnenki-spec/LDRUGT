# Собирает mod\UgtText.dll для игр на Mono и mod\il2cpp\UgtText.dll для игр на
# IL2CPP, а для 32-разрядных ещё mod\il2cpp\UgtX86.dll. Нужен Roslyn из Visual Studio Build Tools 2022.
# Готовый файл лежит в проекте, поэтому запускать скрипт нужно только после
# изменения файлов .cs в папке mod.
$ErrorActionPreference = 'Stop'
$mod = Join-Path (Split-Path $PSScriptRoot) 'mod'
$out = Join-Path $mod 'refs'
$csc = Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\*\MSBuild\Current\Bin\Roslyn\csc.exe",
    "$env:ProgramFiles\Microsoft Visual Studio\2022\*\MSBuild\Current\Bin\Roslyn\csc.exe" -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $csc) { throw 'Не найден csc.exe из Visual Studio Build Tools 2022' }
New-Item -ItemType Directory -Force $out | Out-Null
$net = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\mscorlib.dll"
$common = '/nologo', '/noconfig', '/nostdlib', '/target:library', '/optimize', '/deterministic', '/utf8output', "/reference:$net"
function Invoke-Compiler([string[]]$Options) {
    & $csc.FullName @common @Options
    if ($LASTEXITCODE -ne 0) { throw 'Мод не собрался' }
}
$system = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\System.dll"; $translator = "$out\XUnity.AutoTranslator.Plugin.Core.dll"
Invoke-Compiler "/out:$translator", "$mod\server\Refs.cs"
Invoke-Compiler "/out:$mod\server\UgtServer.dll", "/reference:$system", "/reference:$translator", "$mod\server\UgtServer.cs"

$unity = "$out\UnityEngine.CoreModule.dll"; $tmp = "$out\Unity.TextMeshPro.dll"; $loader = "$out\BepInEx.dll"; $font = "$out\UnityEngine.TextRenderingModule.dll"
Invoke-Compiler '/define:UNITY', "/out:$unity", "$mod\Refs.cs"
Invoke-Compiler '/define:FONT', "/out:$font", "/reference:$unity", "$mod\Refs.cs"
Invoke-Compiler '/define:TMP', "/out:$tmp", "/reference:$unity", "$mod\Refs.cs"
Invoke-Compiler '/define:BEPINEX', "/out:$loader", "/reference:$unity", "$mod\Refs.cs"
Invoke-Compiler "/out:$mod\UgtText.dll", "/reference:$unity", "/reference:$tmp", "/reference:$loader", "/reference:$font", "/reference:$translator",
    "$mod\UgtText.cs", "$mod\Swaps.cs", "$mod\Fonts.cs", "$mod\Letters.cs", "$mod\Narrow.cs", "$mod\Spacing.cs", "$mod\Fitting.cs", "$mod\Reflect.cs",
    "$mod\Watcher.cs", "$mod\Ahead.cs", "$mod\Label.cs", "$mod\Original.cs", "$mod\Members.cs", "$mod\Cyrillic.cs"

$cpp = "$mod\il2cpp"; $stub = "$cpp\Refs.cs"
$system = "$out\Il2Cppmscorlib.dll"; $interop = "$out\Il2CppInterop.Runtime.dll"; $base = "$out\base\Il2CppInterop.Runtime.dll"
$core = "$out\BepInEx.Core.dll"; $loader = "$out\BepInEx.Unity.IL2CPP.dll"
New-Item -ItemType Directory -Force "$out\base" | Out-Null
# Эти две библиотеки ссылаются друг на друга, поэтому первая собирается дважды.
Invoke-Compiler '/define:INTEROP', "/out:$base", $stub
Invoke-Compiler '/define:SYSTEM', "/out:$system", "/reference:$base", $stub
Invoke-Compiler '/define:INTEROP', "/out:$interop", "/reference:$system", '/unsafe', $stub, "$cpp\RefsTypes.cs", "$cpp\RefsClass.cs"
Invoke-Compiler '/define:UNITY', "/out:$unity", "/reference:$interop", "/reference:$system", $stub
Invoke-Compiler '/define:CORE', "/out:$core", $stub
Invoke-Compiler '/define:LOADER', "/out:$loader", "/reference:$core", "/reference:$interop", $stub
Invoke-Compiler '/define:IL2CPP', "/out:$cpp\UgtText.dll", "/reference:$unity", "/reference:$system", "/reference:$interop", "/reference:$core", "/reference:$loader", "/reference:$translator",
    "$cpp\UgtText.cs", "$cpp\Fonts.cs", "$mod\Letters.cs", "$mod\Narrow.cs", "$mod\Watcher.cs", "$mod\Ahead.cs", "$mod\Label.cs", "$mod\Original.cs", "$mod\Members.cs", "$mod\Cyrillic.cs"
$preloader = "$out\BepInEx.Preloader.Core.dll"
Invoke-Compiler '/define:PRELOADER', "/out:$preloader", "/reference:$core", $stub
Invoke-Compiler '/unsafe', "/out:$cpp\UgtX86.dll", "/reference:$interop", "/reference:$core", "/reference:$preloader", "$cpp\ShortFields.cs"

Remove-Item -Recurse $out
Get-Item "$mod\UgtText.dll", "$mod\server\UgtServer.dll", "$cpp\UgtText.dll", "$cpp\UgtX86.dll" | Select-Object FullName, Length
