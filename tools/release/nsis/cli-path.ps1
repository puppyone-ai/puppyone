# Installed by the signed per-user installer. Use .NET to preserve long paths,
# unexpanded %variables%, registry type, order and unrelated empty entries.
param(
    [ValidateSet('Install', 'Remove')][string]$Action,
    [string]$Directory,
    [string]$Product
)
$ErrorActionPreference = 'Stop'
if (!$Directory -or $Directory.Contains(';') -or $Directory.Contains('%')) {
    throw 'This installation path cannot be represented in PATH.'
}
$owner = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("Software\Microsoft\Windows\CurrentVersion\Uninstall\$Product")
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
try {
    $raw = $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $type = if ($null -eq $raw) { [Microsoft.Win32.RegistryValueKind]::ExpandString } else { $key.GetValueKind('Path') }
    if ($type -notin @('String', 'ExpandString')) { throw 'Unexpected PATH registry type' }
    $entries = @()
    if ($null -ne $raw) { $entries = @($raw.Split(';')) }
    if ($Action -eq 'Install') {
        if (!(Test-Path -LiteralPath (Join-Path $Directory 'puppyone.exe') -PathType Leaf)) {
            throw 'Missing bundled PuppyOne CLI'
        }
        foreach ($entry in $entries) {
            if ([Environment]::ExpandEnvironmentVariables($entry.Trim().Trim('"')).TrimEnd('\') -ieq $Directory.TrimEnd('\')) {
                return
            }
        }
        $updated = if ($raw) { "$raw;$Directory" } else { $Directory }
        $key.SetValue('Path', $updated, $type)
        $owner.SetValue('PuppyOneCliPath', $Directory)
        $owner.SetValue('PuppyOneCliCreatedPath', [int]($null -eq $raw))
    } elseif ($owner.GetValue('PuppyOneCliPath') -ieq $Directory) {
        for ($i = $entries.Count - 1; $i -ge 0; $i--) {
            if ($entries[$i] -ine $Directory) { continue }
            $remaining = for ($j = 0; $j -lt $entries.Count; $j++) {
                if ($j -ne $i) { $entries[$j] }
            }
            if ($entries.Count -eq 1 -and $owner.GetValue('PuppyOneCliCreatedPath') -eq 1) {
                $key.DeleteValue('Path')
            } else {
                $key.SetValue('Path', ($remaining -join ';'), $type)
            }
            break
        }
    }
} finally {
    $key.Dispose()
    $owner.Dispose()
}
