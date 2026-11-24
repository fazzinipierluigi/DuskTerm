/* Test helper: announces _GTK_FRAME_EXTENTS in _NET_SUPPORTED, as mutter and KWin do.
 * Openbox does not, so GPUI would fall back to server decorations under Xvfb. */
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <stdio.h>

int main(void) {
    Display *display = XOpenDisplay(NULL);
    if (!display) return 1;
    Window root = DefaultRootWindow(display);
    Atom supported = XInternAtom(display, "_NET_SUPPORTED", False);
    Atom extents = XInternAtom(display, "_GTK_FRAME_EXTENTS", False);
    Atom type;
    int format;
    unsigned long count, after;
    unsigned char *value = NULL;
    XGetWindowProperty(display, root, supported, 0, 4096, False, XA_ATOM, &type, &format, &count,
                       &after, &value);
    for (unsigned long i = 0; i < count; i++)
        if (((Atom *)value)[i] == extents) return 0;
    XChangeProperty(display, root, supported, XA_ATOM, 32, PropModeAppend,
                    (unsigned char *)&extents, 1);
    XCloseDisplay(display);
    printf("announced _GTK_FRAME_EXTENTS\n");
    return 0;
}
