<#
.SYNOPSIS
  Launch a windowed program, capture ITS window only to a PNG, then close it.

.DESCRIPTION
  Starts -Exe with -Args, waits for its top-level window, sizes the client area to
  -Width x -Height logical pixels (times the window's DPI scale), waits -WaitMs, captures with
  PrintWindow(PW_RENDERFULLCONTENT) - which works for DirectX / DirectComposition windows - and
  crops to the client area. If that frame comes back blank (all one color), it falls back to
  copying the window's own screen rectangle after bringing it to the front (topmost for the
  capture). Then it closes the window (WM_CLOSE), and kills the process tree if it is still
  running after 5 seconds. Nothing else on the desktop is captured.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\shot.ps1 `
    -Exe target\debug\nostavio.exe -Args "--demo --state sandbox" `
    -Out shots\applications.png
#>
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Alias("Args")][string]$ArgumentList = "",
    [Parameter(Mandatory = $true)][string]$Out,
    [int]$Width = 1280,
    [int]$Height = 800,
    [int]$WaitMs = 2500,
    [int]$TimeoutMs = 20000,
    [switch]$IncludeFrame
)

$ErrorActionPreference = "Stop"

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Collections.Generic;

public static class NvShot {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lp);

    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);

    public static void DpiAware() {
        try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch { } // PER_MONITOR_AWARE_V2
    }

    // The largest visible, unowned top-level window of a process.
    public static IntPtr FindWindow(int pid) {
        IntPtr best = IntPtr.Zero; long bestArea = 0;
        EnumWindows(delegate (IntPtr h, IntPtr lp) {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p != (uint)pid || !IsWindowVisible(h) || GetWindow(h, 4) != IntPtr.Zero) return true;
            RECT r; GetWindowRect(h, out r);
            long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
            if (area > bestArea) { bestArea = area; best = h; }
            return true;
        }, IntPtr.Zero);
        return best;
    }

    public static double Scale(IntPtr h) {
        uint dpi = 96; try { dpi = GetDpiForWindow(h); } catch { }
        return dpi == 0 ? 1.0 : dpi / 96.0;
    }

    // Resize so the client area is w x h physical pixels.
    public static void SizeClient(IntPtr h, int w, int hgt) {
        RECT wr, cr; GetWindowRect(h, out wr); GetClientRect(h, out cr);
        int dw = (wr.Right - wr.Left) - (cr.Right - cr.Left);
        int dh = (wr.Bottom - wr.Top) - (cr.Bottom - cr.Top);
        SetWindowPos(h, IntPtr.Zero, 0, 0, w + dw, hgt + dh, 0x0002 | 0x0004 | 0x0010); // NOMOVE NOZORDER NOACTIVATE
    }

    static Rectangle ClientInWindow(IntPtr h) {
        RECT wr, cr; GetWindowRect(h, out wr); GetClientRect(h, out cr);
        POINT p = new POINT(); ClientToScreen(h, ref p);
        return new Rectangle(p.X - wr.Left, p.Y - wr.Top, cr.Right, cr.Bottom);
    }

    static bool Blank(Bitmap b) {
        Color first = b.GetPixel(b.Width / 2, b.Height / 2);
        int step = Math.Max(1, Math.Min(b.Width, b.Height) / 40);
        for (int y = 0; y < b.Height; y += step)
            for (int x = 0; x < b.Width; x += step)
                if (b.GetPixel(x, y) != first) return false;
        return true;
    }

    // Returns the method used: "printwindow" or "screen". Throws if both are blank.
    public static string Capture(IntPtr h, string path, bool includeFrame) {
        RECT wr; GetWindowRect(h, out wr);
        int w = wr.Right - wr.Left, hgt = wr.Bottom - wr.Top;
        Rectangle crop = includeFrame ? new Rectangle(0, 0, w, hgt) : ClientInWindow(h);
        using (Bitmap full = new Bitmap(w, hgt, PixelFormat.Format32bppArgb)) {
            using (Graphics g = Graphics.FromImage(full)) {
                IntPtr hdc = g.GetHdc();
                bool ok = PrintWindow(h, hdc, 2); // PW_RENDERFULLCONTENT
                g.ReleaseHdc(hdc);
                if (ok) {
                    using (Bitmap c = full.Clone(crop, PixelFormat.Format32bppArgb)) {
                        if (!Blank(c)) { c.Save(path, ImageFormat.Png); return "printwindow"; }
                    }
                }
            }
        }
        // Fallback: the window's own rectangle on screen, with the window brought to the top.
        SetForegroundWindow(h);
        SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002); // HWND_TOPMOST, NOSIZE NOMOVE
        System.Threading.Thread.Sleep(400);
        try {
            using (Bitmap full = new Bitmap(w, hgt, PixelFormat.Format32bppArgb)) {
                using (Graphics g = Graphics.FromImage(full)) {
                    g.CopyFromScreen(wr.Left, wr.Top, 0, 0, new Size(w, hgt));
                }
                using (Bitmap c = full.Clone(crop, PixelFormat.Format32bppArgb)) {
                    if (Blank(c)) throw new Exception("both PrintWindow and the screen copy were blank");
                    c.Save(path, ImageFormat.Png);
                    return "screen";
                }
            }
        } finally {
            SetWindowPos(h, new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002); // HWND_NOTOPMOST
        }
    }

    public static void Close(IntPtr h) { PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero); } // WM_CLOSE
}
"@

[NvShot]::DpiAware()
$exePath = (Resolve-Path $Exe).Path
$outPath = if ([System.IO.Path]::IsPathRooted($Out)) { $Out } else { Join-Path (Get-Location).Path $Out }
$outPath = [System.IO.Path]::GetFullPath($outPath)
New-Item -ItemType Directory -Force -Path ([System.IO.Path]::GetDirectoryName($outPath)) | Out-Null

$startArgs = @{ FilePath = $exePath; PassThru = $true }
if ($ArgumentList.Trim().Length -gt 0) { $startArgs.ArgumentList = $ArgumentList }
$proc = Start-Process @startArgs

try {
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    $hwnd = [IntPtr]::Zero
    while ($hwnd -eq [IntPtr]::Zero) {
        if ($proc.HasExited) { throw "the program exited early (code $($proc.ExitCode))" }
        if ((Get-Date) -gt $deadline) { throw "no window appeared within $TimeoutMs ms" }
        Start-Sleep -Milliseconds 150
        $hwnd = [NvShot]::FindWindow($proc.Id)
    }
    $scale = [NvShot]::Scale($hwnd)
    [NvShot]::SizeClient($hwnd, [int][Math]::Round($Width * $scale), [int][Math]::Round($Height * $scale))
    Start-Sleep -Milliseconds $WaitMs
    $method = [NvShot]::Capture($hwnd, $outPath, [bool]$IncludeFrame)
    Write-Output "captured $outPath via $method at scale $scale"
}
finally {
    if (-not $proc.HasExited) {
        $h = [NvShot]::FindWindow($proc.Id)
        if ($h -ne [IntPtr]::Zero) { [NvShot]::Close($h) }
        if (-not $proc.WaitForExit(5000)) {
            & taskkill.exe /T /F /PID $proc.Id | Out-Null
        }
    }
}
