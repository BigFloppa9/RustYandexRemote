import json
import re
import unittest
import xml.etree.ElementTree as ET

import charts


class Charts(unittest.TestCase):
    def setUp(self):
        self.d = json.loads(charts.DATA.read_text(encoding="utf-8"))

    def svgs(self):
        for name, fn in charts.CHARTS.items():
            for theme, colors in charts.THEMES.items():
                yield name, theme, fn(self.d, colors)

    def test_every_chart_is_valid_xml_with_title_and_size(self):
        for name, theme, svg in self.svgs():
            root = ET.fromstring(svg)
            self.assertTrue(root.get("viewBox"), f"{name}-{theme}")
            self.assertEqual(root.find("{http://www.w3.org/2000/svg}title") is not None, True, f"{name}-{theme}")
            self.assertNotRegex(svg, r"nan|inf|None|Gradient", f"{name}-{theme}")

    def test_numbers_on_the_charts_come_from_the_data(self):
        last = self.d["sizes"][-1]
        got = {name: svg for name, theme, svg in self.svgs() if theme == "dark"}
        self.assertIn(f"{last['bytes'] / 1e6:.2f} MB", got["hero"])
        self.assertIn(str(self.d["tests"]), got["hero"])
        self.assertIn("≈44 MB", got["bench-device"])
        self.assertIn("60–75 MB", got["bench-device"])
        self.assertIn(f"{self.d['sandbox']['python_telegram_stack']['ms']:g} ms", got["bench-startup"])
        for s in self.d["sizes"]:
            self.assertIn(f"v{s['version']}", got["size-history"])

    def test_text_stays_inside_the_canvas(self):
        for name, theme, svg in self.svgs():
            w = float(re.search(r'viewBox="0 0 (\d+)', svg).group(1))
            for m in re.finditer(r'<text x="([\d.]+)"[^>]*font-size="(\d+)"[^>]*text-anchor="(\w+)">([^<]*)<', svg):
                x, size, anchor, body = float(m[1]), int(m[2]), m[3], m[4]
                width = len(body) * size * 0.56
                left = x if anchor == "start" else x - width / 2 if anchor == "middle" else x - width
                self.assertGreaterEqual(left, 0, f"{name}-{theme}: {body}")
                self.assertLessEqual(left + width, w - 20, f"{name}-{theme}: {body}")


if __name__ == "__main__":
    unittest.main()
