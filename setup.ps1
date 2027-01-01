<#
Sets up TermiPlay from nothing, for your Windows user only. In PowerShell:

  irm https://raw.githubusercontent.com/Kanha02052002/termi-play/main/setup.ps1 | iex

It takes the newest released program. While there is none, it builds TermiPlay from its source: then it also gets
Rust (if you don't have it) and a small C toolchain (only for the build, deleted afterwards). Downloads are checked
against a checksum wherever there is one.
#>
# All in one function that is called on the last line: a download that was cut off does nothing.
function Install-TermiPlay {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'Kanha02052002/termi-play'
    # The toolchain is pinned, together with its checksum.
    $kit = 'https://github.com/skeeto/w64devkit/releases/download/v2.12.1/w64devkit-x64-2.12.1.7z.exe'
    $kitSum = '4b83a2d99084cd47a63d7845cfcf6cb21423a2b941ef59f7b17d152d82e3333a'
    $rust = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-gnu/rustup-init.exe'
    $chain = 'stable-x86_64-pc-windows-gnu'

    function Say([string]$Text) { Write-Host "  $Text" }
    function Save([string]$From, [string]$To, [string]$Sum) {
        Invoke-WebRequest $From -OutFile $To -UseBasicParsing
        if ($Sum -and (Get-FileHash -LiteralPath $To -Algorithm SHA256).Hash -ne $Sum) {
            throw "The download of $([IO.Path]::GetFileName($To)) doesn't match its checksum, so nothing was installed."
        }
    }
    # Programs write their progress to the error stream; only their exit code says whether they failed.
    function Invoke-Step([string]$What, [scriptblock]$Do) {
        $ErrorActionPreference = 'Continue'
        & $Do
        if ($LASTEXITCODE) { throw "$What didn't work (code $LASTEXITCODE). The lines above say why." }
    }

    Write-Host "`nTermiPlay setup`n"
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'TermiPlay needs 64-bit Windows.' }
    $exe = Join-Path $env:LOCALAPPDATA 'Programs\termi-play\termi-play.exe'
    if (Get-Process termi-play -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw 'TermiPlay is open. Close it, then run this again.' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 'Tls12'

    $work = Join-Path ([IO.Path]::GetTempPath()) "tp-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
    [IO.Directory]::CreateDirectory($work) | Out-Null
    $path = $env:Path
    $target = $env:CARGO_TARGET_DIR
    try {
        $released = $false
        try {
            $r = Invoke-WebRequest "https://github.com/$repo/releases/latest/download/SHA256SUMS" -Method Head -UseBasicParsing
            $released = $r.StatusCode -eq 200
        } catch {
            # No release yet is fine; no connection is not.
            if (-not $_.Exception.Response) { throw "GitHub couldn't be reached. Check the connection, then run this again." }
        }
        if ($released) {
            $installer = Join-Path $work 'install.ps1'
            Save "https://raw.githubusercontent.com/$repo/main/install.ps1" $installer
        } else {
            Say 'There is no ready-made TermiPlay yet, so it is built on this PC.'
            Say 'That takes 5 to 20 minutes, and about 3 GB while it is building.'
            $drive = [IO.Path]::GetPathRoot($work)
            if ((New-Object IO.DriveInfo $drive).AvailableFreeSpace -lt 4GB) { throw "Building needs 4 GB of free space on $drive" }

            $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
            $env:Path = "$env:Path;$(Join-Path $cargoHome 'bin')"
            if (-not (Get-Command rustup.exe -ErrorAction SilentlyContinue)) {
                Say '1 of 4  Getting Rust from rust-lang.org. It stays installed; "rustup self uninstall" removes it.'
                $sum = [Text.Encoding]::ASCII.GetString((Invoke-WebRequest "$rust.sha256" -UseBasicParsing).RawContentStream.ToArray()).Trim().Split(' ')[0]
                if ($sum -notmatch '^[0-9a-fA-F]{64}$') { throw "Rust's checksum couldn't be read, so nothing was installed." }
                Save $rust (Join-Path $work 'rustup-init.exe') $sum
                Invoke-Step 'Installing Rust' { & (Join-Path $work 'rustup-init.exe') -y --profile minimal --default-toolchain $chain }
            } else {
                Say '1 of 4  Rust is there already.'
                # One that is there is left as it is, not updated.
                if (-not (rustup toolchain list | Where-Object { $_ -like "$chain*" })) {
                    Invoke-Step 'Getting the Rust toolchain' { rustup toolchain install $chain --profile minimal --no-self-update }
                }
            }

            Say '2 of 4  Getting the C toolchain for the build...'
            Save $kit (Join-Path $work 'kit.exe') $kitSum
            Start-Process (Join-Path $work 'kit.exe') -ArgumentList '-y', "-o`"$work`"" -Wait -WindowStyle Hidden
            $bin = Join-Path $work 'w64devkit\bin'
            if (-not (Test-Path -LiteralPath (Join-Path $bin 'gcc.exe'))) { throw "The C toolchain couldn't be unpacked, so nothing was installed." }
            # Rust asks for this library by name; in this toolchain libgcc.a has what belongs in it, so an empty one will do.
            $lib = Get-ChildItem -LiteralPath (Join-Path $work 'w64devkit\lib\gcc') -Recurse -Filter libgcc.a | Where-Object { $_.Directory.Name -ne '32' } | Select-Object -First 1
            [IO.File]::WriteAllText((Join-Path $lib.DirectoryName 'libgcc_eh.a'), "!<arch>`n")
            $env:Path = "$bin;$env:Path"

            Say '3 of 4  Getting the source and building it...'
            Save "https://github.com/$repo/archive/refs/heads/main.zip" (Join-Path $work 'source.zip')
            Expand-Archive -LiteralPath (Join-Path $work 'source.zip') -DestinationPath (Join-Path $work 'src')
            $source = (Get-ChildItem -LiteralPath (Join-Path $work 'src') -Directory | Select-Object -First 1).FullName
            # install.ps1 looks for the program beside itself.
            $env:CARGO_TARGET_DIR = Join-Path $source 'target'
            # Cargo also follows settings in the folders above the one it runs in, and those can start programs. It runs
            # in the source, and settings that aren't this user's own stop the build: other users can write to C:\.
            for ($up = Split-Path $source; $up; $up = Split-Path $up) {
                if ($up -eq $env:USERPROFILE -or (Join-Path $up '.cargo') -eq $cargoHome) { continue }
                foreach ($name in 'config', 'config.toml') {
                    $found = Join-Path $up ".cargo\$name"
                    if (Test-Path -LiteralPath $found) { throw "$found would change how TermiPlay is built, so nothing was installed. If you don't know that file, don't trust it." }
                }
            }
            Push-Location -LiteralPath $source
            try { Invoke-Step 'Building TermiPlay' { cargo "+$chain" build --release --locked } }
            finally { Pop-Location }
            $installer = Join-Path $source 'install.ps1'
            Say '4 of 4  Installing...'
        }
        # A process of its own, so the rules for scripts on this PC stay as they are.
        Invoke-Step 'Installing TermiPlay' { powershell.exe -NoProfile -ExecutionPolicy Bypass -File $installer }

        # Windows puts a stand-in for Python there that only opens the Store.
        if (-not (Get-Command python.exe -ErrorAction SilentlyContinue | Where-Object { $_.Source -notlike '*\WindowsApps\*' })) {
            if (Get-Command winget.exe -ErrorAction SilentlyContinue) {
                Say 'Getting Python, so YouTube songs start sooner and need less memory...'
                winget install --id Python.Python.3.13 --exact --source winget --scope user --silent --accept-package-agreements --accept-source-agreements | Out-Null
                if ($LASTEXITCODE) { Say "Python couldn't be added. TermiPlay works without it, only slower." }
            } else {
                Say 'Tip: with Python from python.org, YouTube songs start sooner and need less memory.'
            }
        }
        if (-not (Get-Command wt.exe -ErrorAction SilentlyContinue)) {
            Say 'Tip: covers and icons need Windows Terminal: winget install Microsoft.WindowsTerminal'
        }
    } finally {
        $env:Path = $path
        $env:CARGO_TARGET_DIR = $target
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    # The command works in this window at once.
    $dir = Split-Path $exe
    if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$env:Path;$dir" }
}
Install-TermiPlay
