# Sets this PC's screen to 1600x900: Windows starts plain virtual screens at 1024x768.
Add-Type @"
using System; using System.Runtime.InteropServices;
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)] public struct Mode {
  [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string device; public short spec, driver, size, extra; public int fields, x, y, turn, stretch; public short color, duplex, yres, tt, collate;
  [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string form; public short dpi; public int bits, w, h, flags, hz, r1, r2, r3, r4, r5, r6, r7, r8; }
public class Screen {
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] static extern bool EnumDisplaySettings(string device, int n, ref Mode m);
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] static extern int ChangeDisplaySettings(ref Mode m, int flags);
  public static int Set(int w, int h) { var m = new Mode(); m.size = (short)Marshal.SizeOf(m); for (int i = 0; EnumDisplaySettings(null, i, ref m); i++) if (m.w == w && m.h == h) return ChangeDisplaySettings(ref m, 1); return -1; } }
"@
"screen $([Screen]::Set(1600, 900))"
