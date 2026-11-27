"""Two dock windows with struts (a top panel and a bottom dock), so the window manager sets a
work area smaller than the screen: `python3 strut_panel.py <width> <height> <top> <bottom>`.
Runs until killed. Uses libX11 through ctypes: the smoke image has no python-xlib."""
import ctypes
import sys
import time

width, height, top, bottom = (int(arg) for arg in sys.argv[1:5])
x = ctypes.cdll.LoadLibrary("libX11.so.6")
x.XOpenDisplay.restype = ctypes.c_void_p
x.XDefaultRootWindow.restype = ctypes.c_ulong
x.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x.XCreateSimpleWindow.restype = ctypes.c_ulong
x.XCreateSimpleWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                                  ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong,
                                  ctypes.c_ulong]
x.XInternAtom.restype = ctypes.c_ulong
x.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
x.XChangeProperty.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong,
                              ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_int]
x.XMapWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x.XFlush.argtypes = [ctypes.c_void_p]

display = x.XOpenDisplay(None)
root = x.XDefaultRootWindow(display)


def atom(name):
    return x.XInternAtom(display, name, 0)


def panel(y, h, strut):
    window = x.XCreateSimpleWindow(display, root, 0, y, width, h, 0, 0, 0x333333)
    cardinal, atom_type = atom(b"CARDINAL"), atom(b"ATOM")
    partial = (ctypes.c_long * 12)(*strut)
    x.XChangeProperty(display, window, atom(b"_NET_WM_STRUT_PARTIAL"), cardinal, 32, 0, partial, 12)
    plain = (ctypes.c_long * 4)(*strut[:4])
    x.XChangeProperty(display, window, atom(b"_NET_WM_STRUT"), cardinal, 32, 0, plain, 4)
    kind = (ctypes.c_long * 1)(atom(b"_NET_WM_WINDOW_TYPE_DOCK"))
    x.XChangeProperty(display, window, atom(b"_NET_WM_WINDOW_TYPE"), atom_type, 32, 0, kind, 1)
    x.XMapWindow(display, window)


panel(0, top, [0, 0, top, 0, 0, 0, 0, 0, 0, width - 1, 0, 0])
panel(height - bottom, bottom, [0, 0, 0, bottom, 0, 0, 0, 0, 0, 0, 0, width - 1])
x.XFlush(display)
while True:
    time.sleep(3600)
