# DAT Q02 — Contrôles Rust d’intégrité des appels MCP

Le dossier Q02 d’origine définit les trois frontières.
Le module Rust `mcp_biba` assemble les contrôles d’invocation, de lecture et
d’écriture du moteur autour d’un adaptateur de confiance. Les empreintes
portent sur les octets reçus, sans transformation JSON. Les labels sont
attribués par l’hôte ou le transport authentifié, indépendamment du contenu
renvoyé par le serveur. Le mandat limite l’appel à un outil en lecture seule.
L’approbation d’écriture lie les octets admis et le mandat courant à la
destination et à la révision autorisées.

La recette `biba-q02-mcp-gates` couvre l’appel nominal, les refus d’invocation,
les substitutions du retour, le refus Biba de lecture et d’écriture, les
changements de mandat et de cible, ainsi que l’effet incertain à rapprocher.
La convention d’empreinte, la révision croissante du récepteur et les garanties
d’atomicité appartiennent au contrat de l’adaptateur. Le propriétaire du point
d’effet et le serveur pilote réels restent à attribuer par le responsable métier.
