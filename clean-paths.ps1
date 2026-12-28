# Runs a command (a cargo build) so that the program it makes does not name this computer's folders: the compiler writes the path of every
# source file into it, and with that the account's name. clean-paths.ps1 cargo build --release -p rustytree
# Look at the result before giving it to anybody: Select-String -Path <exe> -Pattern $env:USERNAME
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" }
# (the last one that fits is taken)
$flags = "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$rustup=rustup",
    "--remap-path-prefix=$(Split-Path $PSScriptRoot)=src", "--remap-path-prefix=$PSScriptRoot=rustytree", '-Clink-arg=/PDBALTPATH:%_PDB%'
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$program, $rest = $args
& $program @rest
exit $LASTEXITCODE
