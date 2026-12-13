$ErrorActionPreference = 'Stop'

# Cargo's test executable can live under a hashed build directory. ConPTY
# looks for its pinned runtime relative to that executable, even in CI.
$artifacts = cargo test -p oxideterm-gpui-terminal --lib --no-run --message-format=json-render-diagnostics |
    ForEach-Object { ConvertFrom-Json -InputObject $_ } |
    Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'oxideterm_gpui_terminal' -and $_.profile.test -and $_.executable }
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if (@($artifacts).Count -ne 1) { throw 'Expected one terminal library test executable from Cargo' }

$testExecutable = $artifacts.executable
python scripts/release/conpty_runtime.py --target x86_64-pc-windows-msvc --destination (Split-Path -Parent $testExecutable)
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& $testExecutable --ignored --exact terminal_view::tests::input_tests::bundled_conpty_delivers_distinct_ctrl_j_and_enter_events
exit $LASTEXITCODE
