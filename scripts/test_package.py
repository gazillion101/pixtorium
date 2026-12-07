"""D-4: the Mac app asks for the newest macOS that anything inside it needs."""
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import package  # noqa: E402


def macho(minos, old_style=False):
    """A 64-bit Mach-O header with one load command naming its oldest macOS."""
    v = (minos[0] << 16) | (minos[1] << 8) | minos[2]
    if old_style:
        cmd = struct.pack('<IIII', 0x24, 16, v, v)
    else:
        cmd = struct.pack('<IIIIII', 0x32, 24, 1, v, v, 0)
    head = b'\xcf\xfa\xed\xfe' + struct.pack('<IIIIIII', 0x0100000c, 0, 2, 1, len(cmd), 0, 0)
    return head + cmd


def universal(*parts):
    table, body, at = b'', b'', 8 + 20 * len(parts)
    for p in parts:
        table += struct.pack('>IIIII', 0, 0, at + len(body), len(p), 0)
        body += p
    return b'\xca\xfe\xba\xbe' + struct.pack('>I', len(parts)) + table + body


class MinimumMacOS(unittest.TestCase):
    def write(self, d, name, data):
        path = os.path.join(d, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, 'wb') as f:
            f.write(data)
        return path

    def test_a_program_says_its_oldest_macos(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(package.macho_min_os(self.write(d, 'a', macho((13, 3, 0)))), (13, 3, 0))
            self.assertEqual(package.macho_min_os(self.write(d, 'b', macho((11, 0, 0), True))),
                             (11, 0, 0))
            both = universal(macho((11, 0, 0)), macho((13, 0, 0)))
            self.assertEqual(package.macho_min_os(self.write(d, 'c', both)), (13, 0, 0))
            self.assertIsNone(package.macho_min_os(self.write(d, 'd.txt', b'words')))
            self.assertIsNone(package.macho_min_os(self.write(d, 'e', b'')))

    def test_the_app_asks_for_the_newest_its_parts_need(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, 'Contents/MacOS/pixtorium', macho((11, 0, 0)))
            self.write(d, 'Contents/Resources/NOTICE.txt', b'words')
            self.assertEqual(package.bundle_min_os(d), '12.0')
            self.write(d, 'Contents/Resources/sd/sd-server', macho((13, 0, 0)))
            self.write(d, 'Contents/Resources/llama/llama-server', macho((13, 3, 0)))
            self.assertEqual(package.bundle_min_os(d), '13.3')
            self.write(d, 'Contents/Resources/llama/lib.dylib', macho((14, 2, 1)))
            self.assertEqual(package.bundle_min_os(d), '14.2.1')


if __name__ == '__main__':
    unittest.main()
