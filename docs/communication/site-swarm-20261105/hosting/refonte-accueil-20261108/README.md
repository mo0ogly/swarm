# Refonte de l’accueil — préparation du 8 novembre 2026

[English](README.en.md)

**État : intégrée et construite localement, non publiée.** Le site public est
passé entre-temps à la release `20261108-industrie-198687e6de8b` (publiée par
une autre session à 21:14). La refonte a été reconstruite sur cette base et
chaînée avec le SEO, documenté dans le dossier local `../seo-20261108/`,
sortie `/media/fpizzi/Lexar/site-refonte-seo-20261108/`. Le nouvel article
Industrie apparaît automatiquement à la une, ce qui confirme sur des données
réelles la compatibilité avec les ajouts d’articles. Les chiffres ci-dessous
(396/397 fichiers) décrivent la première construction, sur la base Renseignement. Aucun fichier du VPS,
aucune configuration Nginx, aucun DNS ni aucun lien `current` n’a été modifié.

## Objet

Appliquer à `fr.html`, `en.html` et `index.html` la refonte validée par Fabrice
sur le canvas de conception (accueils FR et EN) :

- encadré marine « De la proposition à l’effet » avec étapes numérotées ;
- exemple « tableau vert » avec deux pastilles d’état ;
- cartes « Comprendre avant d’approfondir » et filet doré des trois questions ;
- catalogue réorganisé : article à la une + autres secteurs, trois cartes
  illustrées, puis trois listes thématiques ; bande maturité arrondie.

Les textes existants ne sont pas réécrits. Seuls sont ajoutés les pastilles,
les titres des trois thèmes et les étiquettes « Nouveau » / « Dans les autres
secteurs » (FR/EN, dans `home-layout.json`). Le regroupement thématique est un
choix éditorial de la refonte, pas une catégorie issue des articles.

## Fichiers

- `build_home_redesign.py` — transformation, fonctions documentées.
- `home-layout.json` — vitrine, thèmes et libellés FR/EN.
- `test_build_home_redesign.py` — 9 tests (témoin, idempotence, ajout futur
  d’article, refus : slug absent, index ≠ fr, carte dupliquée, sortie existante,
  slug placé deux fois). Fixtures sous `.swarm-fixtures/`, rien sous `/tmp`.
- `build-report.json` — rapport généré localement, avec les inventaires et le delta.

## Contrat

L’option `--report` crée un fichier neuf en dehors des arborescences source et de sortie. Un fichier existant est préservé.

- Entrée : un arbre public complet. Utilisé : `/media/fpizzi/Lexar/renseignement-site-20261108/stage`,
  dont les 396 empreintes égalent `../renseignement-20261108/public-inventory.json`
  (revérifié après construction : entrée inchangée).
- Sortie : `/media/fpizzi/Lexar/refonte-accueil-20261108/stage`, 397 fichiers.
  Delta limité à `fr.html`, `en.html`, `index.html` (copie de `fr.html`) et au
  nouveau `home.css` ; `site.css` et les 392 autres fichiers sont identiques.
- `home.css` est chargé seulement par l’accueil et toutes ses règles sont
  limitées à `body.home-v2` : les six autres pages qui partagent `site.css`
  ne changent pas.
- Compatibilité avec `../prepare_article_addition.py` : l’accueil garde un seul
  `<div class="article-grid">`. Une carte insérée juste après devient l’article
  à la une ; une nouvelle exécution du script replace le reste (idempotente).
- Chaque carte d’entrée apparaît une seule fois en sortie ; un slug configuré
  absent, une carte dupliquée ou une structure inattendue arrêtent le script.

```bash
python3 build_home_redesign.py /media/fpizzi/Lexar/renseignement-site-20261108/stage /media/fpizzi/Lexar/refonte-accueil-20261108/stage --report build-report.json
```

## Vérifications effectuées

- Tests : `python3 -m unittest test_build_home_redesign` → 9 OK.
- Serveur local `127.0.0.1:8961` sur la sortie : FR et EN, 31 liens internes
  et 31 ressources sans erreur, 26 cartes, pastilles et thèmes traduits.
- Géométrie à 1024 px : à la une à gauche, quatre secteurs à droite, trois
  cartes et trois listes de six ; aucun débordement horizontal.
- 375 px (FR, EN) : contenu empilé, aucun débordement.
- Deux défauts trouvés puis corrigés : note de portée blanche sur fond marine
  (illisible) et grille du haut non empilée sur mobile (règle prioritaire sur
  le point de rupture de `site.css`).

## Limites et reprise

- Inspection visuelle complète non faite : le panneau du navigateur était
  masqué après la première capture. Contrôles faits par mesure DOM seulement.
- Hors périmètre, préexistant : les six liens de l’en-tête commun font 22 px
  de haut, sous la cible tactile de 44 px.
- Publication : le `deploy.py` des articles refuse ce delta (il n’autorise
  qu’une route `articles/<slug>/`). Il faut une variante dédiée qui n’autorise
  que ces quatre fichiers, avec la même base, le même verrou, les mêmes
  témoins LIA et le même retour arrière, et l’accord explicite de Fabrice.
