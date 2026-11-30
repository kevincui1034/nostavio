<#
.SYNOPSIS
  Capture an already-running program's window (by process id) to a PNG. Leaves it running.

.DESCRIPTION
  The sibling of shot.ps1 for live walkthroughs: finds the largest visible top-level window of
  -ProcessId (or, with -Title, the visible window of that process whose title contains it, e.g.
  the takeover window), optionally sizes its client area to -Width x -Height logical pixels,
  waits -WaitMs, and captures it with PrintWindow(PW_RENDERFULLCONTENT), cropped to the client
  area. If that frame is blank it falls back to copying the window's own screen rectangle with
  the window brought to the top for the capture. Nothing else on the desktop is captured, and
  the window is not closed.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\shot-window.ps1 -ProcessId 1234 `
    -Out shots\live\roles.png -Width 1280 -Height 800
#>
param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    [Parameter(Mandatory = $true)][string]$Out,
    [string]$Title = "",
    [int]$Width = 0,
    [int]$Height = 0,
    [int]$WaitMs = 300,
    [switch]$IncludeFrame
)

$ErrorActionPreference = "Stop"

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;

public static class NvShotWin {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lp);

    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);

    public static void DpiAware() {
        try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch { }
    }

    // The largest visible, unowned top-level window of a process (whose title contains `title`
    // when it is not empty).
    public static IntPtr Find(int pid, string title) {
        IntPtr best = IntPtr.Zero; long bestArea = 0;
        EnumWindows(delegate (IntPtr h, IntPtr lp) {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p != (uint)pid || !IsWindowVisible(h) || GetWindow(h, 4) != IntPtr.Zero) return true;
            if (title.Length > 0) {
                StringBuilder sb = new StringBuilder(512); GetWindowText(h, sb, 512);
                if (sb.ToString().IndexOf(title, StringComparison.OrdinalIgnoreCase) < 0) return true;
            }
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

    public static void SizeClient(IntPtr h, int w, int hgt) {
        RECT wr, cr; GetWindowRect(h, out wr); GetClientRect(h, out cr);
        int dw = (wr.Right - wr.Left) - (cr.Right - cr.Left);
        int dh = (wr.Bottom - wr.Top) - (cr.Bottom - cr.Top);
        SetWindowPos(h, IntPtr.Zero, 0, 0, w + dw, hgt + dh, 0x0002 | 0x0004 | 0x0010);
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

    public static string Capture(IntPtr h, string path, bool includeFrame) {
        RECT wr; GetWindowRect(h, out wr);
        int w = wr.Right - wr.Left, hgt = wr.Bottom - wr.Top;
        Rectangle crop = includeFrame ? new Rectangle(0, 0, w, hgt) : ClientInWindow(h);
        using (Bitmap full = new Bitmap(w, hgt, PixelFormat.Format32bppArgb)) {
            using (Graphics g = Graphics.FromImage(full)) {
                IntPtr hdc = g.GetHdc();
                bool ok = PrintWindow(h, hdc, 2);
                g.ReleaseHdc(hdc);
                if (ok) {
                    using (Bitmap c = full.Clone(crop, PixelFormat.Format32bppArgb)) {
                        if (!Blank(c)) { c.Save(path, ImageFormat.Png); return "printwindow"; }
                    }
                }
            }
        }
        SetForegroundWindow(h);
        SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002);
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
            SetWindowPos(h, new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002);
        }
    }
}
"@

[NvShotWin]::DpiAware()
$outPath = if ([System.IO.Path]::IsPathRooted($Out)) { $Out } else { Join-Path (Get-Location).Path $Out }
$outPath = [System.IO.Path]::GetFullPath($outPath)
New-Item -ItemType Directory -Force -Path ([System.IO.Path]::GetDirectoryName($outPath)) | Out-Null

$hwnd = [NvShotWin]::Find($ProcessId, $Title)
if ($hwnd -eq [IntPtr]::Zero) { throw "no visible window for process $ProcessId (title '$Title')" }
$scale = [NvShotWin]::Scale($hwnd)
if ($Width -gt 0 -and $Height -gt 0) {
    [NvShotWin]::SizeClient($hwnd, [int][Math]::Round($Width * $scale), [int][Math]::Round($Height * $scale))
}
Start-Sleep -Milliseconds $WaitMs
$method = [NvShotWin]::Capture($hwnd, $outPath, [bool]$IncludeFrame)
Write-Output "captured $outPath via $method at scale $scale"
