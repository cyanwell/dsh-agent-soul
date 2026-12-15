
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding($false)
$request = [Console]::In.ReadToEnd() | ConvertFrom-Json
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
if (-not ('SoulCuaNative' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
public static class SoulCuaNative {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; public POINT(int x, int y) { X=x; Y=y; } }
  public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public UIntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public UIntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Explicit)] struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION U; }
  const uint INPUT_MOUSE = 0, INPUT_KEYBOARD = 1;
  const uint MOUSEEVENTF_LEFTDOWN = 0x0002, MOUSEEVENTF_LEFTUP = 0x0004, MOUSEEVENTF_RIGHTDOWN = 0x0008, MOUSEEVENTF_RIGHTUP = 0x0010, MOUSEEVENTF_MIDDLEDOWN = 0x0020, MOUSEEVENTF_MIDDLEUP = 0x0040, MOUSEEVENTF_WHEEL = 0x0800;
  const uint KEYEVENTF_KEYUP = 0x0002, KEYEVENTF_UNICODE = 0x0004;
  const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000, TOKEN_QUERY = 0x0008, TOKEN_ELEVATION_CLASS = 20;
  [DllImport("user32.dll", SetLastError=true)] public static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int maxCount);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT point);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int command);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
  [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint count, INPUT[] inputs, int size);
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, int processId);
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool GetTokenInformation(IntPtr token, int infoClass, out int info, int length, out int returned);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
  public static string Elevation(int processId) {
    IntPtr process = IntPtr.Zero, token = IntPtr.Zero;
    try {
      process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, processId);
      if (process == IntPtr.Zero || !OpenProcessToken(process, TOKEN_QUERY, out token)) return "unknown";
      int value, returned;
      if (!GetTokenInformation(token, (int)TOKEN_ELEVATION_CLASS, out value, sizeof(int), out returned)) return "unknown";
      return value == 0 ? "standard" : "elevated";
    } catch { return "unknown"; }
    finally { if (token != IntPtr.Zero) CloseHandle(token); if (process != IntPtr.Zero) CloseHandle(process); }
  }
  public static object[] ListWindows() {
    List<object> rows = new List<object>();
    EnumWindows(delegate(IntPtr hwnd, IntPtr lParam) {
      try {
        if (!IsWindowVisible(hwnd)) return true;
        RECT rect;
        if (!GetWindowRect(hwnd, out rect) || rect.Right <= rect.Left || rect.Bottom <= rect.Top) return true;
        uint processId;
        GetWindowThreadProcessId(hwnd, out processId);
        Process process = Process.GetProcessById((int)processId);
        StringBuilder title = new StringBuilder(2048);
        GetWindowText(hwnd, title, title.Capacity);
        rows.Add(new { hwnd=hwnd.ToInt64().ToString(), pid=(int)processId, processName=process.ProcessName,
          title=title.ToString(), left=rect.Left, top=rect.Top, right=rect.Right, bottom=rect.Bottom,
          width=rect.Right-rect.Left, height=rect.Bottom-rect.Top, elevation=Elevation((int)processId) });
      } catch { }
      return true;
    }, IntPtr.Zero);
    return rows.ToArray();
  }
  static bool Mouse(uint flags, uint data=0) {
    INPUT i = new INPUT { type=INPUT_MOUSE, U=new INPUTUNION { mi=new MOUSEINPUT { mouseData=data, dwFlags=flags, dwExtraInfo=UIntPtr.Zero } } };
    return SendInput(1, new INPUT[] { i }, Marshal.SizeOf(typeof(INPUT))) == 1;
  }
  static bool Key(ushort vk, bool down) {
    INPUT i = new INPUT { type=INPUT_KEYBOARD, U=new INPUTUNION { ki=new KEYBDINPUT { wVk=vk, dwFlags=down ? 0u : KEYEVENTF_KEYUP, dwExtraInfo=UIntPtr.Zero } } };
    return SendInput(1, new INPUT[] { i }, Marshal.SizeOf(typeof(INPUT))) == 1;
  }
  static bool Unicode(ushort scan, bool down) {
    INPUT i = new INPUT { type=INPUT_KEYBOARD, U=new INPUTUNION { ki=new KEYBDINPUT { wScan=scan, dwFlags=KEYEVENTF_UNICODE | (down ? 0u : KEYEVENTF_KEYUP), dwExtraInfo=UIntPtr.Zero } } };
    return SendInput(1, new INPUT[] { i }, Marshal.SizeOf(typeof(INPUT))) == 1;
  }
  public static bool ToggleMouse(string button, bool down) {
    uint flags = button == "left" ? (down ? MOUSEEVENTF_LEFTDOWN : MOUSEEVENTF_LEFTUP)
      : button == "right" ? (down ? MOUSEEVENTF_RIGHTDOWN : MOUSEEVENTF_RIGHTUP)
      : button == "middle" ? (down ? MOUSEEVENTF_MIDDLEDOWN : MOUSEEVENTF_MIDDLEUP) : 0;
    if (flags == 0) throw new ArgumentException("unsupported mouse button");
    return Mouse(flags);
  }
  public static bool ClickAt(int x, int y, string button) {
    if (!SetCursorPos(x, y)) return false;
    try { if (!ToggleMouse(button, true)) return false; return true; }
    finally { ToggleMouse(button, false); }
  }
  public static bool TypeText(string text) {
    foreach (char c in text) {
      bool sent = false;
      try { sent = Unicode(c, true); }
      finally { Unicode(c, false); }
      if (!sent) return false;
    }
    return true;
  }
  public static bool Hotkey(int[] keys) {
    List<int> pressed = new List<int>();
    try {
      foreach (int key in keys) { if (!Key((ushort)key, true)) return false; pressed.Add(key); }
      return true;
    } finally { for (int i=pressed.Count-1; i>=0; --i) Key((ushort)pressed[i], false); }
  }
  public static bool ScrollAt(int x, int y, int delta) {
    return SetCursorPos(x, y) && Mouse(MOUSEEVENTF_WHEEL, unchecked((uint)delta));
  }
  public static bool Release(string kind, string value) {
    if (kind == "mouse") return ToggleMouse(value, false);
    if (kind == "key") return Key(Convert.ToUInt16(value), false);
    if (kind == "unicode") return Unicode(Convert.ToUInt16(value), false);
    return false;
  }
}
'@
}

function Clean-Text([string]$value) {
  if ($null -eq $value) { return '' }
  return ($value -replace '(?i)[A-Z]:\\(?:[^\\/:*?"<>|\r\n]+\\)*[^\\/:*?"<>|\r\n]*', '[PATH]' -replace '\\\\[^\\]+\\[^\\]+(?:\\[^\\]+)*', '[PATH]')
}
function Get-WindowInfo([string]$handleText) {
  $handle = [IntPtr]([Int64]$handleText)
  if (-not [SoulCuaNative]::IsWindow($handle)) { throw 'window is no longer available' }
  $rect = New-Object SoulCuaNative+RECT
  if (-not [SoulCuaNative]::GetWindowRect($handle, [ref]$rect)) { throw 'window bounds unavailable' }
  [uint32]$windowPid = 0
  [void][SoulCuaNative]::GetWindowThreadProcessId($handle, [ref]$windowPid)
  $proc = Get-Process -Id ([int]$windowPid) -ErrorAction Stop
  if ($null -ne $request.expectedPid -and [int]$request.expectedPid -ne [int]$windowPid) { throw 'window process identity changed' }
  if ($null -ne $request.expectedProcessName -and [string]$request.expectedProcessName -ine [string]$proc.ProcessName) { throw 'window process identity changed' }
  $titleBuffer = New-Object System.Text.StringBuilder 2048
  [void][SoulCuaNative]::GetWindowText($handle, $titleBuffer, $titleBuffer.Capacity)
  return [pscustomobject]@{
    hwnd = $handle.ToInt64().ToString(); pid = [int]$windowPid; processName = $proc.ProcessName;
    title = (Clean-Text $titleBuffer.ToString()); left = $rect.Left; top = $rect.Top;
    right = $rect.Right; bottom = $rect.Bottom; width = ($rect.Right - $rect.Left); height = ($rect.Bottom - $rect.Top);
    elevation = [SoulCuaNative]::Elevation([int]$windowPid)
  }
}
function Assert-Point([object]$window, [int]$x, [int]$y) {
  if ($x -lt $window.left -or $x -ge $window.right -or $y -lt $window.top -or $y -ge $window.bottom) { throw 'point is outside the selected window' }
  $hit = [SoulCuaNative]::WindowFromPoint([SoulCuaNative+POINT]::new($x, $y))
  $targetRoot = [SoulCuaNative]::GetAncestor([IntPtr]([Int64]$window.hwnd), 2)
  $hitRoot = [SoulCuaNative]::GetAncestor($hit, 2)
  if ($hitRoot -eq [IntPtr]::Zero -or $hitRoot -ne $targetRoot) { throw 'another window obscures the selected target point' }
}
function Focus-SelectedWindow([string]$handleText) {
  $handle = [IntPtr]([Int64]$handleText)
  [void][SoulCuaNative]::SetForegroundWindow($handle)
  for ($attempt = 0; $attempt -lt 10; $attempt++) {
    if ([SoulCuaNative]::GetForegroundWindow() -eq $handle) { return }
    Start-Sleep -Milliseconds 20
  }
  throw 'Windows refused to focus the selected window'
}

try {
  switch ([string]$request.operation) {
    'listWindows' {
      $rows = [SoulCuaNative]::ListWindows()
      $windows = New-Object System.Collections.Generic.List[object]
      foreach ($row in $rows) {
        $windows.Add([pscustomobject]@{
          hwnd=[string]$row.hwnd; pid=[int]$row.pid; processName=[string]$row.processName; title=(Clean-Text ([string]$row.title));
          left=[int]$row.left; top=[int]$row.top; right=[int]$row.right; bottom=[int]$row.bottom;
          width=[int]$row.width; height=[int]$row.height; elevation=[string]$row.elevation
        })
      }
      $result = @{ windows = @($windows.ToArray()) }
    }
    'captureWindow' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      if ($info.width -le 0 -or $info.height -le 0 -or ($info.width * $info.height) -gt 40000000) { throw 'window image dimensions are invalid or too large' }
      $bitmap = [System.Drawing.Bitmap]::new([int]$info.width, [int]$info.height)
      $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
      try {
        $dc = $graphics.GetHdc()
        try { $printed = [SoulCuaNative]::PrintWindow([IntPtr]([Int64]$request.hwnd), $dc, 2) }
        finally { $graphics.ReleaseHdc($dc) }
        if (-not $printed) { $graphics.CopyFromScreen([int]$info.left, [int]$info.top, 0, 0, $bitmap.Size) }
        $stream = New-Object System.IO.MemoryStream
        try { $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png); $encoded = [Convert]::ToBase64String($stream.ToArray()) }
        finally { $stream.Dispose() }
      } finally { $graphics.Dispose(); $bitmap.Dispose() }
      $result = @{ hwnd=$info.hwnd; pid=$info.pid; processName=$info.processName; title=$info.title; width=$info.width; height=$info.height; contentType='image/png'; base64=$encoded }
    }
    'inspectUiTree' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]([Int64]$request.hwnd))
      $maxDepth = [Math]::Max(0, [Math]::Min(12, [int]$request.maxDepth))
      $maxElements = [Math]::Max(1, [Math]::Min(1200, [int]$request.maxElements))
      $script:visited = 0
      function Read-Element($element, [int]$depth) {
        if ($null -eq $element -or $script:visited -ge $maxElements) { return $null }
        $script:visited++
        try { $current = $element.Current } catch { return $null }
        $bounds = $current.BoundingRectangle
        $name = Clean-Text ([string]$current.Name)
        if ($current.IsPassword) { $name = '[REDACTED]' }
        $children = New-Object System.Collections.Generic.List[object]
        if ($depth -lt $maxDepth -and $script:visited -lt $maxElements) {
          try {
            $child = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetFirstChild($element)
            while ($null -ne $child -and $script:visited -lt $maxElements) {
              $node = Read-Element $child ($depth + 1)
              if ($null -ne $node) { $children.Add($node) }
              $child = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetNextSibling($child)
            }
          } catch { }
        }
        return @{ controlType=[string]$current.ControlType.ProgrammaticName; name=$name; automationId=(Clean-Text ([string]$current.AutomationId)); isEnabled=[bool]$current.IsEnabled; isPassword=[bool]$current.IsPassword; bounds=@{x=[int]$bounds.X;y=[int]$bounds.Y;width=[int]$bounds.Width;height=[int]$bounds.Height}; children=@($children.ToArray()) }
      }
      $tree = Read-Element $root 0
      $result = @{ hwnd=$info.hwnd; pid=$info.pid; processName=$info.processName; title=$info.title; maxDepth=$maxDepth; elementCount=$script:visited; truncated=($script:visited -ge $maxElements); tree=$tree }
    }
    'focusWindow' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      [void][SoulCuaNative]::ShowWindow([IntPtr]([Int64]$request.hwnd), 9)
      Focus-SelectedWindow $info.hwnd
      $result = @{ ok=$true; hwnd=$info.hwnd }
    }
    'movePointer' {
      $info = Get-WindowInfo ([string]$request.hwnd); Assert-Point $info ([int]$request.x) ([int]$request.y)
      if (-not [SoulCuaNative]::SetCursorPos([int]$request.x, [int]$request.y)) { throw 'Windows refused pointer movement' }
      $result = @{ ok=$true; x=[int]$request.x; y=[int]$request.y }
    }
    'toggleMouse' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      if ([string]$request.direction -eq 'down') { Assert-Point $info ([int]$request.x) ([int]$request.y) }
      if (-not [SoulCuaNative]::ToggleMouse([string]$request.button, ([string]$request.direction -eq 'down'))) { throw 'Windows refused mouse input' }
      $result = @{ ok=$true; button=[string]$request.button; direction=[string]$request.direction; x=$request.x; y=$request.y; hwnd=$info.hwnd }
    }
    'typeText' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      Focus-SelectedWindow $info.hwnd
      if (-not [SoulCuaNative]::TypeText([string]$request.text)) { throw 'Windows refused text input' }
      $result = @{ ok=$true; hwnd=$info.hwnd; characterCount=([string]$request.text).Length }
    }
    'pressHotkey' {
      $info = Get-WindowInfo ([string]$request.hwnd)
      Focus-SelectedWindow $info.hwnd
      if (-not [SoulCuaNative]::Hotkey([int[]]$request.keys)) { throw 'Windows refused keyboard input' }
      $result = @{ ok=$true; hwnd=$info.hwnd; keys=@($request.names) }
    }
    'scroll' {
      $info = Get-WindowInfo ([string]$request.hwnd); Assert-Point $info ([int]$request.x) ([int]$request.y)
      if (-not [SoulCuaNative]::ScrollAt([int]$request.x, [int]$request.y, [int]$request.delta)) { throw 'Windows refused scroll input' }
      $result = @{ ok=$true; hwnd=$info.hwnd; x=[int]$request.x; y=[int]$request.y; delta=[int]$request.delta }
    }
    'releaseInputs' {
      $failures = New-Object System.Collections.Generic.List[string]
      foreach ($button in @($request.mouse)) { try { if (-not [SoulCuaNative]::Release('mouse', [string]$button)) { $failures.Add('mouse') } } catch { $failures.Add('mouse') } }
      foreach ($key in @($request.keys)) { try { if (-not [SoulCuaNative]::Release('key', [string]$key)) { $failures.Add('key') } } catch { $failures.Add('key') } }
      foreach ($codeUnit in @($request.unicode)) { try { if (-not [SoulCuaNative]::Release('unicode', [string]$codeUnit)) { $failures.Add('unicode') } } catch { $failures.Add('unicode') } }
      if ($failures.Count -gt 0) { throw 'one or more held inputs could not be released' }
      $result = @{ ok=$true; releasedMouse=@($request.mouse); releasedKeys=@($request.keys); releasedUnicode=@($request.unicode) }
    }
    default { throw 'unknown provider operation' }
  }
  [Console]::Out.WriteLine((ConvertTo-Json -InputObject $result -Depth 16 -Compress))
} catch {
  [Console]::Out.WriteLine((ConvertTo-Json -InputObject @{ ok=$false; error='Windows UI Automation operation failed' } -Compress))
  exit 2
}

