"""Regression tests for build_home_redesign.py on small synthetic release trees.

Fixtures live under <repo>/.swarm-fixtures (never the default TMPDIR). Each
refusal case is preceded by the valid witness built with the same helper.
"""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import build_home_redesign as home  # noqa: E402

REPO = HERE.parents[4]
FIXTURES = REPO / '.swarm-fixtures'

LAYOUT = {
    'showcase': ['swarm-c'],
    'themes': [{'id': 't', 'label': {'fr': 'Thème', 'en': 'Theme'}, 'slugs': ['swarm-d', 'swarm-e']}],
    'labels': {lang: {'latest': 'L', 'others': 'O', 'badgePass': 'P', 'badgeFail': 'F'} for lang in ('fr', 'en')},
}


def card(slug, lang):
    """Return one homepage card in the markup prepare_article_addition.py writes."""
    href = f'articles/{slug}/{lang}.html'
    return (f'<article class="article-card"><a href="{href}"><img alt="" src="articles/{slug}/c.png"/>'
            f'<h3>{slug} title</h3></a><p>{slug} teaser</p><a class="read-link" href="{href}">Read</a></article>')


def homepage(lang, slugs):
    """Return a minimal homepage holding every section the redesign touches."""
    cards = ''.join(card(s, lang) for s in slugs)
    return (f'<!DOCTYPE html><html lang="{lang}"><head><link href="site.css" rel="stylesheet"/></head><body>'
            '<section class="hero"><aside class="control-path"><ol><li>a</li><li>b</li><li>c</li></ol></aside></section>'
            '<section class="why-section"><aside class="example-note"><h3>x</h3><p>y</p></aside></section>'
            f'<section class="catalogue" id="articles"><div class="article-grid">{cards}</div></section></body></html>')


def make_tree(root, slugs=('swarm-a', 'swarm-b', 'swarm-c', 'swarm-d', 'swarm-e')):
    """Write a synthetic release tree (homepages, index copy, site.css, one article)."""
    root.mkdir(parents=True)
    for lang in ('fr', 'en'):
        (root / f'{lang}.html').write_text(homepage(lang, slugs), encoding='utf-8')
    (root / 'index.html').write_bytes((root / 'fr.html').read_bytes())
    (root / 'site.css').write_text('body{}', encoding='utf-8')
    (root / 'articles/swarm-a').mkdir(parents=True)
    (root / 'articles/swarm-a/fr.html').write_text('article', encoding='utf-8')
    return root


def slugs_in(path, selector):
    """Return the card slugs found under ``selector`` in a built homepage."""
    soup = home.BeautifulSoup(path.read_text(encoding='utf-8'), 'html.parser')
    return [home.card_slug(c, soup.html['lang']) for c in soup.select(selector + ' article.article-card')]


class BuildHomeRedesignTest(unittest.TestCase):
    def setUp(self):
        FIXTURES.mkdir(mode=0o700, exist_ok=True)
        self.work = Path(tempfile.mkdtemp(prefix='home-redesign-', dir=FIXTURES))
        self.layout = self.work / 'layout.json'
        self.layout.write_text(json.dumps(LAYOUT), encoding='utf-8')

    def tearDown(self):
        home.shutil.rmtree(self.work)

    def build(self, baseline, name='out'):
        return home.build(baseline, self.work / name, self.layout)

    def test_witness_places_cards_and_limits_delta(self):
        base = make_tree(self.work / 'base')
        report = self.build(base)
        out = self.work / 'out'
        self.assertEqual(set(report['delta']), {'fr.html', 'en.html', 'index.html', 'home.css'})
        self.assertEqual((out / 'site.css').read_bytes(), (base / 'site.css').read_bytes())
        self.assertEqual((out / 'index.html').read_bytes(), (out / 'fr.html').read_bytes())
        for lang in ('fr', 'en'):
            page = out / f'{lang}.html'
            self.assertEqual(slugs_in(page, '.article-grid'), ['swarm-a', 'swarm-b'])
            self.assertEqual(slugs_in(page, '.home-showcase'), ['swarm-c'])
            self.assertEqual(slugs_in(page, '.home-theme'), ['swarm-d', 'swarm-e'])
            text = page.read_text(encoding='utf-8')
            self.assertIn('class="home-v2"', text)
            self.assertIn(f'home.css?v={report["homeCssVersion"]}', text)
            self.assertEqual(text.count('home-badges'), 1)

    def test_rebuild_is_idempotent(self):
        first = self.build(make_tree(self.work / 'base'))
        second = home.build(self.work / 'out', self.work / 'out2', self.layout)
        self.assertEqual(set(second['delta']), set())
        self.assertEqual(first['homeCssVersion'], second['homeCssVersion'])

    def test_future_article_insertion_becomes_featured(self):
        self.build(make_tree(self.work / 'base'))
        out = self.work / 'out'
        opening = '<div class="article-grid">'
        for lang in ('fr', 'en'):
            page = out / f'{lang}.html'
            text = page.read_text(encoding='utf-8')
            self.assertEqual(text.count(opening), 1)
            page.write_text(text.replace(opening, opening + card('swarm-new', lang), 1), encoding='utf-8')
        (out / 'index.html').write_bytes((out / 'fr.html').read_bytes())
        home.build(out, self.work / 'out2', self.layout)
        for lang in ('fr', 'en'):
            self.assertEqual(slugs_in(self.work / 'out2' / f'{lang}.html', '.article-grid')[0], 'swarm-new')

    def test_refuses_layout_slug_absent_from_page(self):
        self.build(make_tree(self.work / 'witness'), 'witness-out')
        base = make_tree(self.work / 'base', slugs=('swarm-a', 'swarm-c', 'swarm-d'))
        with self.assertRaisesRegex(home.LayoutError, 'absent'):
            self.build(base)

    def test_refuses_index_differing_from_fr(self):
        self.build(make_tree(self.work / 'witness'), 'witness-out')
        base = make_tree(self.work / 'base')
        (base / 'index.html').write_text('other', encoding='utf-8')
        with self.assertRaisesRegex(home.LayoutError, 'index.html'):
            self.build(base)

    def test_refuses_duplicate_card(self):
        self.build(make_tree(self.work / 'witness'), 'witness-out')
        base = make_tree(self.work / 'base', slugs=('swarm-a', 'swarm-a', 'swarm-c', 'swarm-d', 'swarm-e'))
        with self.assertRaisesRegex(home.LayoutError, 'Duplicate'):
            self.build(base)

    def test_refuses_existing_output(self):
        base = make_tree(self.work / 'base')
        self.build(base)
        with self.assertRaisesRegex(home.LayoutError, 'already exists'):
            self.build(base)

    def test_cli_report_requires_fresh_path_outside_release_trees(self):
        base = make_tree(self.work / 'base')
        output = self.work / 'out'
        existing = self.work / 'existing.json'
        existing.write_bytes(b'original')
        expected = home.inventory(base)
        argv = ['build_home_redesign.py', str(base), str(output), '--layout', str(self.layout)]
        for report in (base / 'fr.html', output / 'report.json', existing):
            with self.subTest(report=report):
                with patch.object(sys, 'argv', [*argv, '--report', str(report)]):
                    with self.assertRaisesRegex(home.LayoutError, 'Report'):
                        home.main()
                self.assertFalse(output.exists())
                self.assertEqual(home.inventory(base), expected)
                self.assertEqual(existing.read_bytes(), b'original')

        fresh = self.work / 'fresh.json'
        with patch.object(sys, 'argv', [*argv, '--report', str(fresh)]):
            home.main()
        report = json.loads(fresh.read_bytes())
        self.assertEqual(set(report['delta']), home.MANAGED)
        self.assertEqual(home.inventory(base), expected)

    def test_refuses_slug_placed_twice(self):
        bad = dict(LAYOUT, showcase=['swarm-d'])
        self.layout.write_text(json.dumps(bad), encoding='utf-8')
        with self.assertRaisesRegex(home.LayoutError, 'twice'):
            home.load_layout(self.layout)


if __name__ == '__main__':
    unittest.main()
