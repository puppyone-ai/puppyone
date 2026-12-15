<#
.SYNOPSIS
  Windows live GPUI + WebView2 smoke harness for puppy-one-rust.
.DESCRIPTION
  Runs `puppy-one-rust.exe` inside an isolated `PUPPYONE_RUST_DATA_DIR` seeded
  with duplicate verbatim `\\?\` paths and `"locale": "system"`, then opens:
    1. A Markdown document containing KaTeX math + Mermaid flowchart
       (verifying non-blocking WebView2 `RenderService` + `CapturePreview`).
    2. An HTML document (verifying non-blocking async WebView2 mount without
       `RefCell already borrowed` re-entrancy panics).
  Verifies process liveness, WebView2 child HWND mounting, and `recent_projects`
  verbatim-prefix deduplication. Optionally saves `PrintWindow` PNG captures to
  `-OutDir`.
#>
param(
  [string]$ExePath = '',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $ExePath) {
  $candidates = @(
    'D:\dev-tools\live\puppy-one-rust.exe',
    (Join-Path $repoRoot 'target\debug\puppy-one-rust.exe')
  )
  foreach ($c in $candidates) {
    if (Test-Path $c) { $ExePath = $c; break }
  }
}
if (-not $ExePath -or -not (Test-Path $ExePath)) {
  throw "puppy-one-rust.exe not found. Pass -ExePath or build `cargo build --bin puppy-one-rust`."
}

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class PoWinSmoke {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder text, int maxCount);
    public const uint PW_RENDERFULLCONTENT = 2;
    public const uint WM_MOUSEMOVE = 0x0200;
    public const uint WM_LBUTTONDOWN = 0x0201;
    public const uint WM_LBUTTONUP = 0x0202;
    public const uint WM_ACTIVATE = 0x0006;
    public const uint WM_SETFOCUS = 0x0007;
    public static IntPtr MakeLParam(int x, int y) { return (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)); }
    public static void ClickClient(IntPtr hwnd, int x, int y) {
        IntPtr lp = MakeLParam(x, y);
        PostMessageW(hwnd, WM_ACTIVATE, (IntPtr)1, IntPtr.Zero);
        PostMessageW(hwnd, WM_SETFOCUS, IntPtr.Zero, IntPtr.Zero);
        PostMessageW(hwnd, WM_MOUSEMOVE, IntPtr.Zero, lp);
        System.Threading.Thread.Sleep(60);
        PostMessageW(hwnd, WM_LBUTTONDOWN, (IntPtr)1, lp);
        System.Threading.Thread.Sleep(60);
        PostMessageW(hwnd, WM_LBUTTONUP, IntPtr.Zero, lp);
    }
    public static IntPtr FindMainWindow(uint pid) {
        IntPtr best = IntPtr.Zero; long bestArea = -1;
        EnumWindows((hWnd, lParam) => {
            uint wpid = 0; GetWindowThreadProcessId(hWnd, out wpid);
            if (wpid != pid || !IsWindowVisible(hWnd)) return true;
            RECT r; if (!GetWindowRect(hWnd, out r)) return true;
            long area = (long)(r.Right - r.Left) * (long)(r.Bottom - r.Top);
            if (area > bestArea && (r.Right - r.Left) > 200 && (r.Bottom - r.Top) > 200) { bestArea = area; best = hWnd; }
            return true;
        }, IntPtr.Zero);
        return best;
    }
    public static bool HasChildClass(IntPtr parent, string className) {
        bool found = false;
        EnumChildWindows(parent, (hWnd, lParam) => {
            var cls = new StringBuilder(128);
            GetClassName(hWnd, cls, 128);
            if (cls.ToString() == className) { found = true; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@
[void][PoWinSmoke]::SetProcessDpiAwarenessContext([IntPtr](-4))

function Capture-Optional {
  param([IntPtr]$Hwnd, [string]$FileName)
  if (-not $OutDir) { return }
  New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
  $rect = New-Object PoWinSmoke+RECT
  [void][PoWinSmoke]::GetWindowRect($Hwnd, [ref]$rect)
  $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
  $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  try {
    $hdc = $g.GetHdc()
    try { [void][PoWinSmoke]::PrintWindow($Hwnd, $hdc, [PoWinSmoke]::PW_RENDERFULLCONTENT) } finally { $g.ReleaseHdc($hdc) }
    $bmp.Save((Join-Path $OutDir $FileName), [System.Drawing.Imaging.ImageFormat]::Png)
  } finally { $g.Dispose(); $bmp.Dispose() }
}

$tmpRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("po-win-smoke-" + [System.Guid]::NewGuid().ToString('N').Substring(0, 8))
$projDir = Join-Path $tmpRoot 'workspace'
$dataDir = Join-Path $tmpRoot 'data'
New-Item -ItemType Directory -Path $projDir -Force | Out-Null
New-Item -ItemType Directory -Path $dataDir -Force | Out-Null

$md = @'
# Windows GPUI Smoke

Inline math: $E = mc^2$

```mermaid
graph LR
  A[GPUI] --> B[Async WebView2]
```
'@
[System.IO.File]::WriteAllText((Join-Path $projDir '01-math-mermaid.md'), $md, [System.Text.UTF8Encoding]::new($false))
[System.IO.File]::WriteAllText((Join-Path $projDir '02-webview2.html'), '<!doctype html><html><body><h1>WebView2 OK</h1></body></html>', [System.Text.UTF8Encoding]::new($false))

$verbatimProj = "\\?\$projDir"
$prefs = @"
{
  "version": 2,
  "locale": "system",
  "first_run_sign_in_completed": true,
  "copied_template_checked": true,
  "recent_projects": [
    { "path": "$($verbatimProj.Replace('\','\\'))", "name": "workspace", "opened_at": 1795875420 },
    { "path": "$($projDir.Replace('\','\\'))", "name": "workspace", "opened_at": 1795875421 }
  ]
}
"@
[System.IO.File]::WriteAllText((Join-Path $dataDir 'preferences.json'), $prefs, [System.Text.UTF8Encoding]::new($false))

$errLog = Join-Path $tmpRoot 'stderr.log'
$outLog = Join-Path $tmpRoot 'stdout.log'
$prevIsolated = $env:PUPPYONE_ISOLATED_HOST
$env:PUPPYONE_ISOLATED_HOST = "1"
$prevDataDir = $env:PUPPYONE_RUST_DATA_DIR
$env:PUPPYONE_RUST_DATA_DIR = $dataDir

$proc = $null
try {
  $proc = Start-Process -FilePath $ExePath -WorkingDirectory $repoRoot -ArgumentList "`"$projDir`"" -RedirectStandardError $errLog -RedirectStandardOutput $outLog -PassThru
  $hwnd = [IntPtr]::Zero
  for ($i = 0; $i -lt 45; $i++) {
    if ($proc.HasExited) { throw "Process exited prematurely during startup (code $($proc.ExitCode))" }
    Start-Sleep -Milliseconds 350
    $h = [PoWinSmoke]::FindMainWindow([uint32]$proc.Id)
    if ($h -ne [IntPtr]::Zero) { $hwnd = $h; break }
  }
  if ($hwnd -eq [IntPtr]::Zero) { throw "Main GPUI window did not appear." }

  Start-Sleep -Seconds 4
  if ($proc.HasExited) { throw "Process crashed on KaTeX/Mermaid Markdown (code $($proc.ExitCode))" }
  Capture-Optional -Hwnd $hwnd -FileName 'smoke-01-math-mermaid.png'

  # Open 02-webview2.html
  [PoWinSmoke]::ClickClient($hwnd, 120, 145)
  Start-Sleep -Seconds 4
  if ($proc.HasExited) { throw "Process crashed on HTML WebView2 (code $($proc.ExitCode))" }
  if (-not [PoWinSmoke]::HasChildClass($hwnd, 'PuppyOneWebView2Host')) {
    throw "Expected PuppyOneWebView2Host child HWND to mount for HTML viewer."
  }
  Capture-Optional -Hwnd $hwnd -FileName 'smoke-02-html.png'

  Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 400

  $saved = Get-Content (Join-Path $dataDir 'preferences.json') -Raw | ConvertFrom-Json
  if ($saved.recent_projects.Count -ne 1) {
    throw "Expected recent_projects to deduplicate to 1 entry, got $($saved.recent_projects.Count)."
  }
  if ($saved.recent_projects[0].path.StartsWith('\\?\')) {
    throw "Verbatim prefix leaked into saved recent_projects: $($saved.recent_projects[0].path)"
  }
  Write-Output '{"passed":true,"checks":["startup","math_mermaid_alive","html_webview2_alive","webview2_hwnd_mounted","verbatim_path_dedup"]}'
} catch {
  if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
  if (Test-Path $errLog) {
    Write-Error ("STDERR:`n" + (Get-Content $errLog -Raw))
  }
  throw
} finally {
  $env:PUPPYONE_RUST_DATA_DIR = $prevDataDir
    $env:PUPPYONE_ISOLATED_HOST = $prevIsolated
  Remove-Item -Recurse -Force $tmpRoot -ErrorAction SilentlyContinue
}
