"""Gives the CEF bootstrap program the icon, name and version of the browser.

    python brand.py PROGRAM COMPILED_RESOURCES
"""

import ctypes
import ctypes.wintypes as wt
import struct
import sys

kernel = ctypes.WinDLL("kernel32", use_last_error=True)
kernel.LoadLibraryExW.restype = wt.HMODULE
kernel.LoadLibraryExW.argtypes = [wt.LPCWSTR, wt.HANDLE, wt.DWORD]
kernel.FreeLibrary.argtypes = [wt.HMODULE]
kernel.BeginUpdateResourceW.restype = wt.HANDLE
kernel.UpdateResourceW.argtypes = [
    wt.HANDLE, ctypes.c_void_p, ctypes.c_void_p, wt.WORD, ctypes.c_void_p, wt.DWORD]
kernel.EndUpdateResourceW.argtypes = [wt.HANDLE, wt.BOOL]
ICON, ICONS, VERSION = 3, 14, 16


def ok(value):
    if not value:
        raise ctypes.WinError(ctypes.get_last_error())
    return value


def existing(program):
    """Type, name and language of the icons and versions that are there."""
    found = []
    name_type = ctypes.WINFUNCTYPE(wt.BOOL, wt.HMODULE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p)
    language_type = ctypes.WINFUNCTYPE(
        wt.BOOL, wt.HMODULE, ctypes.c_void_p, ctypes.c_void_p, wt.WORD, ctypes.c_void_p)
    kernel.EnumResourceNamesW.argtypes = [wt.HMODULE, ctypes.c_void_p, name_type, ctypes.c_void_p]
    kernel.EnumResourceLanguagesW.argtypes = [
        wt.HMODULE, ctypes.c_void_p, ctypes.c_void_p, language_type, ctypes.c_void_p]
    module = ok(kernel.LoadLibraryExW(program, None, 2))

    def each(module, kind, name, _):
        text = name if name < 65536 else ctypes.wstring_at(name)

        def language(_module, _kind, _name, code, _):
            found.append((kind, text, code))
            return True

        kernel.EnumResourceLanguagesW(module, kind, name, language_type(language), None)
        return True

    for kind in (ICON, ICONS, VERSION):
        kernel.EnumResourceNamesW(module, kind, name_type(each), None)
    kernel.FreeLibrary(module)
    return found


def compiled(path):
    """The entries of a .res file with numbers as names."""
    data = open(path, "rb").read()
    at = 0
    while at < len(data):
        size, header = struct.unpack_from("<II", data, at)
        if size:
            mark, kind, mark2, name = struct.unpack_from("<HHHH", data, at + 8)
            assert mark == mark2 == 0xFFFF, "only numbers"
            language = struct.unpack_from("<H", data, at + 22)[0]
            yield kind, name, language, data[at + header:at + header + size]
        at += (header + size + 3) & ~3


def pointer(name):
    return name if isinstance(name, int) else ctypes.cast(ctypes.c_wchar_p(name), ctypes.c_void_p)


def main():
    program, resources = sys.argv[1:]
    old, new = existing(program), list(compiled(resources))
    assert {ICON, ICONS, VERSION} <= {entry[0] for entry in new}
    handle = ok(kernel.BeginUpdateResourceW(program, False))
    for kind, name, language in old:
        ok(kernel.UpdateResourceW(handle, kind, pointer(name), language, None, 0))
    for kind, name, language, data in new:
        ok(kernel.UpdateResourceW(handle, kind, name, language, data, len(data)))
    ok(kernel.EndUpdateResourceW(handle, False))
    assert {e[:3] for e in new} == set(existing(program)), "resources differ"


main()
