$ErrorActionPreference = 'Stop'
# Run only on a test VM. Read and modify just the new Notepad window.
if ([Environment]::OSVersion.Version.Build -ne 7601) { throw 'Expected Windows 7 SP1' }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class LabEdit {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]
 public static extern IntPtr FindWindowEx(IntPtr parent,IntPtr after,string cls,string caption);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")]
 public static extern IntPtr SetText(IntPtr hwnd,uint msg,IntPtr n,string value);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")]
 public static extern IntPtr ReadText(IntPtr hwnd,uint msg,IntPtr n,StringBuilder value);
 [DllImport("user32.dll")]
 public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
 public static string Check(IntPtr window,string text){
  if(window==IntPtr.Zero)throw new Exception("Notepad not ready");
  IntPtr edit=FindWindowEx(window,IntPtr.Zero,"Edit",null);
  if(edit==IntPtr.Zero)throw new Exception("Notepad edit control missing");
  SetWindowPos(window,new IntPtr(-1),80,100,610,330,64);
  SetText(edit,12,IntPtr.Zero,text);
  StringBuilder read=new StringBuilder(256);
  ReadText(edit,13,new IntPtr(read.Capacity),read);
  return read.ToString();
 }
}
'@
$n=Start-Process "$env:SystemRoot\system32\notepad.exe" -PassThru -WindowStyle Normal
try {
 $n.WaitForInputIdle(20000) | Out-Null
 Start-Sleep -Milliseconds 700
 $n.Refresh()
 $actual=[LabEdit]::Check($n.MainWindowHandle,'MARKER')
 Write-Output ('TEXT='+$actual)
 Start-Sleep -Milliseconds 600
 $r=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds
 $b=New-Object System.Drawing.Bitmap($r.Width,$r.Height)
 $g=[System.Drawing.Graphics]::FromImage($b)
 $g.CopyFromScreen(0,0,0,0,$b.Size)
 $m=New-Object System.IO.MemoryStream
 $b.Save($m,[System.Drawing.Imaging.ImageFormat]::Png)
 [Console]::Out.WriteLine('PNG='+[System.Convert]::ToBase64String($m.ToArray()))
 $g.Dispose()
 $m.Dispose()
 $b.Dispose()
} finally {
 if (!$n.HasExited) { $n.Kill() }
}
