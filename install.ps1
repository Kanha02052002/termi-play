<#
Installs TermiPlay for your Windows user. No administrator rights are needed.

  install.ps1                 install, or install again over an older version
  install.ps1 -Uninstall      remove TermiPlay
#>
param([switch]$Uninstall, [int]$Wait = 0)

$ErrorActionPreference = 'Stop'

# Started from Explorer, the window belongs to this script alone and closes with it, so it waits for Enter there.
# Nowhere else: setup.ps1, a build server and other scripts are not Explorer, and an open terminal doesn't name the file.
function Test-OwnWindow([string]$Parent, [string]$Line, [string]$File) {
    $Parent -eq 'explorer' -and $File -and $Line -match [regex]::Escape([IO.Path]::GetFileName($File)) -and $Line -notmatch '\s"?-noe'
}
$own = $false
try {
    $parent = (Get-CimInstance Win32_Process -Filter "ProcessId=$PID").ParentProcessId
    $own = Test-OwnWindow (Get-Process -Id $parent).ProcessName ([Environment]::CommandLine) $PSCommandPath
} catch { }
trap {
    if ($own) { Write-Host "`n$_" -ForegroundColor Red; Read-Host "`nPress Enter to close this window" | Out-Null }
    break
}

$repo = 'Kanha02052002/termi-play'
$asset = 'termi-play-windows-x64.exe'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\termi-play'
$data = Join-Path $env:APPDATA 'termi-play'
$exe = Join-Path $dir 'termi-play.exe'
$icon = Join-Path $dir 'termi-play.ico'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\TermiPlay.lnk'
# 'termi-play setup' adds TermiPlay to Windows Terminal with this file.
$fragment = Join-Path $env:LOCALAPPDATA 'Microsoft\Windows Terminal\Fragments\TermiPlay'
# Left by older versions, which had voice search.
$voice = 'voice-en.tzf', 'voice-hi.tzf', 'voice-speech.onnx', 'voice-en.part', 'voice-hi.part', 'voice-speech.part'

function Set-UserPath([bool]$Add) {
    # Read without expanding, so entries such as %USERPROFILE%\bin stay as they are.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $old = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    # Everything else stays as it is, empty entries too, so uninstalling gives back the path there was before.
    $parts = @($old -split ';')
    $others = @($parts | Where-Object { $_.TrimEnd('\') -ne $dir })
    $new = $old
    if (-not $Add) { $new = $others -join ';' }
    elseif ($others.Count -eq $parts.Count) {
        if (-not $old) { $new = $dir }
        elseif ($old.EndsWith(';')) { $new = "$old$dir;" }
        else { $new = "$old;$dir" }
    }
    if ($new -ne $old) {
        $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
        $key.SetValue('Path', $new, $kind)
        # Tell open programs that the path has changed.
        [Environment]::SetEnvironmentVariable('TERMI_PLAY_PATH_CHANGED', $null, 'User')
    }
    $key.Close()
}

function Remove-Files([string[]]$Names) {
    foreach ($f in $Names) { Remove-Item -LiteralPath (Join-Path $dir $f) -Force -ErrorAction SilentlyContinue }
}

# One check for everything that is downloaded, against the release's list of checksums.
function Save-Download([string]$From, [string]$Name, [string]$To, [string]$Sums) {
    [IO.File]::WriteAllBytes($To, (Invoke-WebRequest "$From/$Name" -UseBasicParsing).RawContentStream.ToArray())
    $line = $Sums -split "`n" | Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$([regex]::Escape($Name))\s*$" } | Select-Object -First 1
    if (-not $line -or (Get-FileHash -LiteralPath $To -Algorithm SHA256).Hash -ne $line.Substring(0, 64)) {
        throw "The download of $Name doesn't match its checksum, so nothing was installed."
    }
}

# Returns whether the shortcut opens in Windows Terminal.
function Add-Shortcut {
    # WScript.Shell can't save under folder names with letters outside the system's code page; IShellLinkW can.
    if (-not ('TermiPlay.Shortcut' -as [type])) {
        $code = @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
namespace TermiPlay {
    // The methods stand in the order Windows has them; those without arguments are never called.
    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW {
        void GetPath(); void GetIDList(); void SetIDList(); void GetDescription();
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string text);
        void GetWorkingDirectory();
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string folder);
        void GetArguments();
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string arguments);
        void GetHotkey(); void SetHotkey(); void GetShowCmd(); void SetShowCmd(); void GetIconLocation();
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string file, int index);
        void SetRelativePath(); void Resolve();
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string file);
    }
    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore {
        void GetCount(); void GetAt(); void GetValue();
        void SetValue(ref PropertyKey key, ref PropVariant value);
        void Commit();
    }
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    struct PropertyKey { public Guid Format; public uint Id; }
    // Windows' PROPVARIANT as far as a string needs it; the second pointer only gives it its full size.
    [StructLayout(LayoutKind.Sequential)]
    struct PropVariant { public ushort Type, Reserved1, Reserved2, Reserved3; public IntPtr Value, Unused; }
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class ShellLink { }
    public static class Shortcut {
        public static void Save(string file, string target, string arguments, string icon, string folder) {
            IShellLinkW link = (IShellLinkW)new ShellLink();
            link.SetPath(target);
            link.SetArguments(arguments);
            if (icon != "") link.SetIconLocation(icon, 0);
            link.SetWorkingDirectory(folder);
            link.SetDescription("TermiPlay");
            SetAppId(link, "TermiPlay");
            ((IPersistFile)link).Save(file, true);
        }
        // The player gives Windows' media panel this app ID; the panel takes its name and icon from the shortcut
        // that carries the same one. A shortcut without it still opens TermiPlay, so a failure is left at that.
        static void SetAppId(IShellLinkW link, string id) {
            PropertyKey key = new PropertyKey { Format = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), Id = 5 };
            PropVariant value = new PropVariant { Type = 31, Value = Marshal.StringToCoTaskMemUni(id) };  // VT_LPWSTR
            try {
                IPropertyStore store = (IPropertyStore)link;
                store.SetValue(ref key, ref value);
                store.Commit();
            }
            catch (Exception) { }
            finally { Marshal.FreeCoTaskMem(value.Value); }
        }
    }
}
'@
        # Add-Type's compiler can't write to such a folder either, so then it works in one of our own under Windows.
        $temp = $env:TEMP
        $tmp = $env:TMP
        $work = $null
        try {
            if ("$temp$tmp" -match '[^\x20-\x7E]') {
                $work = Join-Path $env:SystemRoot "Temp\termiplay-$([guid]::NewGuid().ToString('N'))"
                [IO.Directory]::CreateDirectory($work) | Out-Null
                $env:TEMP = $env:TMP = $work
            }
            Add-Type -TypeDefinition $code
        } finally {
            $env:TEMP = $temp
            $env:TMP = $tmp
            # Not Remove-Item: it lists the parent folder, which only administrators may do there.
            if ($work) { try { [IO.Directory]::Delete($work, $true) } catch { } }
        }
    }
    # In Windows Terminal it opens in a window of its own with the TermiPlay look. The program is named too, so it
    # starts even while Terminal doesn't know the profile yet. Terminal splits commands at ';', hence the escape.
    $wt = Get-Command wt.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $target = $exe
    $arguments = ''
    if ($wt) { $target = $wt.Source; $arguments = "-w new -p TermiPlay `"$($exe.Replace(';', '\;'))`"" }
    $picture = if (Test-Path -LiteralPath $icon) { $icon } else { '' }
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($shortcut)) | Out-Null
    [TermiPlay.Shortcut]::Save($shortcut, $target, $arguments, $picture, $env:USERPROFILE)
    [bool]$wt
}

if ($Uninstall) {
    if ($Wait) { Wait-Process -Id $Wait -Timeout 20 -ErrorAction SilentlyContinue }
    if (Get-Process termi-play -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw 'TermiPlay is open. Close it first.' }
    Set-UserPath $false
    # Only the files TermiPlay puts there.
    Remove-Files ('termi-play.exe', 'termi-play.old', 'termi-play.next', 'termi-play.ico', 'yt-dlp.pyz', 'yt-dlp.exe', 'yt-dlp.part', 'install.ps1' + $voice)
    if ((Test-Path -LiteralPath $dir) -and -not (Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    Remove-Item -LiteralPath $shortcut -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath (Join-Path $fragment 'termi-play.json') -Force -ErrorAction SilentlyContinue
    if ((Test-Path -LiteralPath $fragment) -and -not (Get-ChildItem -LiteralPath $fragment -Force)) { Remove-Item -LiteralPath $fragment }
    Remove-Item -LiteralPath (Join-Path $data 'youtube.login') -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath (Join-Path $data 'apple.login') -Force -ErrorAction SilentlyContinue
    Get-ChildItem -LiteralPath $data -File -Filter 'scrobble.*' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    Get-ChildItem -LiteralPath $data -Directory -Filter 'sign-in*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
    'spotify', 'link-spotify', 'link-youtube' | ForEach-Object { cmd /c "cmdkey /delete:termi-play/$_ >nul 2>nul" }
    Write-Host 'TermiPlay has been removed, and its logins forgotten.'
    if (Test-Path -LiteralPath $data) { Write-Host "Your saved songs, playlists and settings are still in $data" }
    return
}

if (-not [Environment]::Is64BitOperatingSystem) { throw 'TermiPlay needs 64-bit Windows.' }
if (Get-Process termi-play -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw 'TermiPlay is open. Close it, then run this again.' }
Write-Host "`nInstalling TermiPlay`n"

# A program built in this folder comes first; otherwise the newest release is downloaded. This script is kept
# beside the program for 'termi-play uninstall'; when it wasn't run from a file, it comes from the release too.
# Everything is downloaded and checked before anything is installed.
$built = if ($PSScriptRoot) { Join-Path $PSScriptRoot 'target\release\termi-play.exe' }
$download = -not ($built -and (Test-Path -LiteralPath $built))
$program = $built
$script = $PSCommandPath
$me = Join-Path $dir 'install.ps1'
$stage = Join-Path ([IO.Path]::GetTempPath()) "termiplay-$([guid]::NewGuid().ToString('N'))"
try {
    if ($download -or -not $script) {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 'Tls12'
        $ProgressPreference = 'SilentlyContinue'
        $from = "https://github.com/$repo/releases/latest/download"
        Write-Host 'Downloading TermiPlay...'
        [IO.Directory]::CreateDirectory($stage) | Out-Null
        try {
            $sums = (Invoke-WebRequest "$from/SHA256SUMS" -UseBasicParsing).Content
            if ($sums -is [byte[]]) { $sums = [Text.Encoding]::ASCII.GetString($sums) }
            if ($download) {
                $program = Join-Path $stage $asset
                Save-Download $from $asset $program $sums
            }
            if (-not $script) {
                $script = Join-Path $stage 'install.ps1'
                Save-Download $from 'install.ps1' $script $sums
            }
        } catch [Net.WebException] {
            throw "TermiPlay couldn't be downloaded, so nothing was installed. $($_.Exception.Message)"
        }
    }
    [IO.Directory]::CreateDirectory($dir) | Out-Null
    # Put in place in one step, so the old program stays whole if this fails.
    $next = Join-Path $dir 'termi-play.next'
    try {
        Copy-Item -LiteralPath $program $next -Force
        if (Test-Path -LiteralPath $exe) {
            # Windows swaps the two files and keeps the old one until the new one is there.
            $old = Join-Path $dir 'termi-play.old'
            Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
            [IO.File]::Replace($next, $exe, $old, $true)
            Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
        } else {
            Move-Item -LiteralPath $next $exe
        }
    } catch {
        Remove-Item -LiteralPath $next -Force -ErrorAction SilentlyContinue
        throw "TermiPlay couldn't be replaced. If it is open, or another program is using its file, close it and run this again."
    }
    if (-not $download) { Write-Host 'Copied the program built in this folder.' }
    if ($script -ne $me) { Copy-Item -LiteralPath $script $me -Force }
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
Remove-Files $voice

& $exe setup
$ready = $LASTEXITCODE -eq 0
# A shortcut that can't be made is not worth stopping the install for.
$menu = $true
$terminal = $false
try { $terminal = Add-Shortcut } catch { $menu = $false; Write-Warning "TermiPlay couldn't be added to the Start menu: $($_.Exception.Message)" }

Set-UserPath $true
if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$env:Path;$dir" }
$open = if ($menu) { 'Open TermiPlay from the Start menu, or type termi-play.' } else { 'Type termi-play to open TermiPlay.' }
if ($terminal) { $open += ' The TermiPlay icon appears on its tab after all Windows Terminal windows were closed once.' }
if ($ready) { Write-Host "`nDone. $open A new terminal window knows the command too." }
else { Write-Host "`nTermiPlay is installed, but a download above didn't finish. Run: termi-play update" }
if ($own) { Read-Host "`nPress Enter to close this window" | Out-Null }
