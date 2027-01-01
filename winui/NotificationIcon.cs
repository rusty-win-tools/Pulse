using System.Runtime.InteropServices;

namespace RustyPreview;

internal sealed class NotificationIcon : IDisposable
{
    internal enum Command { Open = 1, Exit, Unavailable }

    private const uint Callback = 0x8000 + 115;
    private const uint Add = 0, Modify = 1, Delete = 2, SetFocus = 3, SetVersion = 4;
    private const nuint SubclassId = 0x50554C53;
    private readonly nint hwnd;
    private readonly SubclassProc subclass;
    private readonly Action<Command> dispatch;
    private readonly uint taskbarCreated = RegisterWindowMessageW("TaskbarCreated");
    private bool attached, disposed;
    private nint icon;
    internal bool Available { get; private set; }

    internal NotificationIcon(nint window, Action<Command> dispatch)
    {
        hwnd = window;
        this.dispatch = dispatch;
        subclass = WindowMessage;
    }

    private bool Notify(uint operation)
    {
        var data = new IconData
        {
            Size = (uint)Marshal.SizeOf<IconData>(), Hwnd = hwnd, Id = 1,
            Flags = 1 | 2 | 4 | 0x80, // Message, icon, tooltip and standard tooltip on version 4.
            CallbackMessage = Callback, Icon = icon, Tip = "Pulse - Open dashboard",
            Info = "", Title = "", Version = 4
        };
        return Shell_NotifyIconW(operation, ref data);
    }

    internal bool Install()
    {
        if (disposed || taskbarCreated == 0) return false;
        if (Available && Notify(Modify)) return true;
        Available = false;
        if (!attached) attached = SetWindowSubclass(hwnd, subclass, SubclassId, 0);
        if (!attached) return false;
        if (icon == 0)
            icon = LoadImageW(0, Path.Combine(AppContext.BaseDirectory, "App.ico"), 1,
                GetSystemMetrics(49), GetSystemMetrics(50), 0x10);
        if (icon == 0 || !Notify(Add)) return false;
        Available = Notify(SetVersion);
        if (!Available) Notify(Delete);
        return Available;
    }

    private nint WindowMessage(nint window, uint message, nuint wParam, nint lParam, nuint id, nuint data)
    {
        if (!disposed && message == Callback && Available)
        {
            int type = (int)(lParam & 0xffff);
            if (type is 0x400 or 0x401) dispatch(Command.Open);
            else if (type == 0x7B) ShowMenu(wParam);
            return 0;
        }
        if (!disposed && message == taskbarCreated)
        {
            // Explorer can also broadcast this after DPI changes while our icon still exists.
            if (!Install()) dispatch(Command.Unavailable);
        }
        return DefSubclassProc(window, message, wParam, lParam);
    }

    private void ShowMenu(nuint coordinates)
    {
        var popup = CreatePopupMenu();
        if (popup == 0) { dispatch(Command.Open); return; }
        try
        {
            if (!AppendMenuW(popup, 0, (nuint)Command.Open, "Open Pulse") ||
                !AppendMenuW(popup, 0, (nuint)Command.Exit, "Exit Pulse"))
            {
                dispatch(Command.Open);
                return;
            }
            int x = (short)coordinates, y = (short)(coordinates >> 16);
            if (x == -1 && y == -1 && GetCursorPos(out var point)) (x, y) = (point.X, point.Y);
            SetForegroundWindow(hwnd);
            var choice = (Command)TrackPopupMenu(popup, 0x182, x, y, 0, hwnd, 0);
            PostMessageW(hwnd, 0, 0, 0);
            if (choice is Command.Open or Command.Exit) dispatch(choice);
            else if (!disposed) Notify(SetFocus);
        }
        finally { DestroyMenu(popup); }
    }

    public void Dispose()
    {
        if (disposed) return;
        disposed = true;
        if (Available) Notify(Delete);
        if (attached) RemoveWindowSubclass(hwnd, subclass, SubclassId);
        if (icon != 0) DestroyIcon(icon);
        Available = false;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct IconData
    {
        public uint Size;
        public nint Hwnd;
        public uint Id, Flags, CallbackMessage;
        public nint Icon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Tip;
        public uint State, StateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Info;
        public uint Version;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string Title;
        public uint InfoFlags;
        public Guid Guid;
        public nint BalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    private delegate nint SubclassProc(nint hwnd, uint msg, nuint wp, nint lp, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool SetWindowSubclass(nint hwnd, SubclassProc callback, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool RemoveWindowSubclass(nint hwnd, SubclassProc callback, nuint id);
    [DllImport("comctl32.dll")] private static extern nint DefSubclassProc(nint hwnd, uint msg, nuint wp, nint lp);
    [DllImport("shell32.dll", ExactSpelling = true)] private static extern bool Shell_NotifyIconW(uint op, ref IconData data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern nint LoadImageW(nint module, string path, uint type, int cx, int cy, uint flags);
    [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] private static extern bool DestroyIcon(nint icon);
    [DllImport("user32.dll")] private static extern nint CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern bool AppendMenuW(nint menu, uint flags, nuint id, string label);
    [DllImport("user32.dll")] private static extern int TrackPopupMenu(nint menu, uint flags, int x, int y, int reserved, nint hwnd, nint rect);
    [DllImport("user32.dll")] private static extern bool DestroyMenu(nint menu);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] internal static extern bool SetForegroundWindow(nint hwnd);
    [DllImport("user32.dll", ExactSpelling = true)] private static extern bool PostMessageW(nint hwnd, uint msg, nuint wp, nint lp);
    [DllImport("user32.dll")] internal static extern bool AllowSetForegroundWindow(uint processId);
}
