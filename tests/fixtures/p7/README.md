# P7 — lecture positionnée

La recette `tools/verification/recipes/p7-positioned-read-fixture.json` lance un
enfant de test sous Linux. Le contrôle positif conserve la trace JSON brute d’une
lecture partielle et observe que deux ouvertures successives réutilisent le
même numéro de descripteur. Les refus portent sur l’ancienne génération,
l’empreinte d’un fichier entier et les événements incomplets ou ambigus.

The recipe runs an owned Linux child and retains raw JSON for a partial read
after descriptor number reuse. Negative cases cover a stale open generation,
a whole-file digest and incomplete or ambiguous events.

Les événements sont déclarés par un lecteur coopératif et rapprochés d’octets de
fixture connus. Ils ne démontrent ni l’immuabilité des fichiers ni les lectures
d’un compilateur. The fixture establishes cooperative reading only.
