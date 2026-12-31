# This test runs only inside the disposable Windows GitHub-hosted runner.
# Elevated processes are deliberately refused by the Server.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) {
    throw 'Requires a disposable Windows GitHub-hosted runner.'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal]$identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The runner must exercise the elevated rejection path first.'
}

$name = 'po' + [guid]::NewGuid().ToString('N').Substring(0, 12)
$password = ConvertTo-SecureString ('T5!' + [guid]::NewGuid().ToString('N')) -AsPlainText -Force
$user = New-LocalUser -Name $name -Password $password -AccountExpires (Get-Date).AddHours(1)
$dir = Join-Path $env:SystemDrive "po-test-$name"
try {
    $users = Get-LocalGroup -SID 'S-1-5-32-545'
    if (-not (Get-LocalGroupMember -Group $users | Where-Object { $_.SID -eq $user.SID })) {
        Add-LocalGroupMember -Group $users -Member $user
    }
    New-Item -Type Directory -Path $dir | Out-Null
    Copy-Item (Get-Command node.exe).Source, 'cli/tools/accept-apps.mjs', 'target/release/puppyone-headless-cli.exe', 'target/release/puppyone-server.exe' -Destination $dir
    icacls.exe $dir /grant "*$($user.SID.Value):(OI)(CI)M" | Out-Null
    if ($LASTEXITCODE) { throw 'Cannot prepare the fixture directory' }
    $credential = [pscredential]::new("$env:COMPUTERNAME\$name", $password)
    $result = Start-Process -FilePath "$dir\node.exe" -WorkingDirectory $dir -Credential $credential -LoadUserProfile `
        -ArgumentList 'accept-apps.mjs puppyone-headless-cli.exe puppyone-server.exe --standard-user' `
        -RedirectStandardOutput "$dir\out.log" -RedirectStandardError "$dir\err.log" -PassThru -Wait
    Get-Content "$dir\out.log", "$dir\err.log"
    if ($result.ExitCode -ne 0 -or !(Select-String -Path "$dir\out.log" -SimpleMatch 'Apps IPC passed' -Quiet)) {
        throw 'The standard user Apps acceptance did not pass.'
    }
} finally {
    Remove-LocalUser -SID $user.SID
    if (Test-Path $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
}
