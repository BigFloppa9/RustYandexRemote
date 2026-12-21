import json
import re
import unittest
import xml.etree.ElementTree as ET

import charts


class Charts(unittest.TestCase):
    def setUp(self):
        self.d = json.loads(charts.DATA.read_text(encoding="utf-8"))

    def svgs(self):
        for lang, L in charts.STR.items():
            for name, fn in charts.CHARTS.items():
                for theme, colors in charts.THEMES.items():
                    yield lang, name, theme, fn(self.d, colors, L)

    def test_every_chart_is_valid_xml_with_title_and_size(self):
        for lang, name, theme, svg in self.svgs():
            root = ET.fromstring(svg)
            tag = f"{name}-{theme}-{lang}"
            self.assertTrue(root.get("viewBox"), tag)
            self.assertIsNotNone(root.find("{http://www.w3.org/2000/svg}title"), tag)
            self.assertNotRegex(svg, r"nan|inf|None|Gradient", tag)

    def test_numbers_on_the_charts_come_from_the_data(self):
        last = self.d["sizes"][-1]
        for lang, L in charts.STR.items():
            got = {name: svg for lg, name, theme, svg in self.svgs() if lg == lang and theme == "dark"}
            u = L["mb"]
            self.assertIn(f"{charts.num(L, last['bytes'] / 1e6)} {u}", got["hero"])
            self.assertIn(str(self.d["tests"]), got["hero"])
            self.assertIn(f"≈44 {u}", got["bench-device"])
            self.assertIn(f"60–75 {u}", got["bench-device"])
            ms = self.d["sandbox"]["python_telegram_stack"]["ms"]
            self.assertIn(f"{charts.num(L, ms, 'g')} {L['ms']}", got["bench-startup"])
            for s in self.d["sizes"]:
                self.assertIn(f"v{s['version']}", got["size-history"])

    def test_russian_charts_have_no_english_labels(self):
        for lang, name, theme, svg in self.svgs():
            if lang == "ru":
                self.assertNotRegex(svg, r"Footprint|Smaller|budget|Flash<|Start time|How it fits", f"{name}-{theme}")

    def test_text_stays_inside_the_canvas(self):
        for lang, name, theme, svg in self.svgs():
            w = float(re.search(r'viewBox="0 0 (\d+)', svg).group(1))
            for m in re.finditer(r'<text x="([\d.]+)"[^>]*font-size="(\d+)"[^>]*text-anchor="(\w+)">([^<]*)<', svg):
                x, size, anchor, body = float(m[1]), int(m[2]), m[3], m[4]
                width = len(body) * size * 0.56
                left = x if anchor == "start" else x - width / 2 if anchor == "middle" else x - width
                self.assertGreaterEqual(left, 0, f"{name}-{theme}-{lang}: {body}")
                self.assertLessEqual(left + width, w - 20, f"{name}-{theme}-{lang}: {body}")


if __name__ == "__main__":
    unittest.main()
