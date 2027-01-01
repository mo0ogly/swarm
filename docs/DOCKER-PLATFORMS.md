# Installation Docker — matrice de compatibilité et de qualification

État documentaire au 24 décembre 2026. La version publiée de Docker Engine est [29.10.2](https://docs.docker.com/engine/release-notes/29/) ; Docker Desktop [4.103.0](https://docs.docker.com/desktop/release-notes/#41030), publié le 15 décembre, embarque ce moteur. Ces versions sont des cibles de vérification, pas des versions de Swarm qualifiées.

| Plateforme | Prérequis à examiner | Qualification Swarm |
|---|---|---|
| Linux Ubuntu | [Versions et dépôts pris en charge](https://docs.docker.com/engine/install/ubuntu/) pour l'OS et l'architecture effectifs ; moteur, Compose, Buildx cohérents. | Non établie sur Engine 29.10.2. |
| Windows x86-64 | [Docker Desktop, mode conteneurs Linux](https://docs.docker.com/desktop/setup/install/windows-install/) ; version Windows maintenue, WSL 2.1.5 minimum, virtualisation et ressources compatibles. | Aucun installateur PowerShell natif suivi identifié dans cette révision ; recette non exécutée. |
| Windows ARM | La publication 4.103.0 indique Early Access. | Non qualifié ; ne pas assimiler à x86-64. |
| macOS Apple Silicon / Intel | [Docker Desktop pour le processeur correspondant](https://docs.docker.com/desktop/setup/install/mac-install/) ; version macOS prise en charge, ressources et architecture de l'image. | Deux qualifications distinctes, non exécutées. Le shell Linux n'est pas réputé compatible. |

## Contrôles de réception et limites

- Identifier séparément la version de Desktop quand applicable, le client, le serveur, Compose et Buildx ; un client présent ne démontre ni un serveur local accessible ni un contexte adéquat.
- Vérifier les prérequis, le contexte souhaité et la compatibilité des images. Ne pas traiter une vérification Windows ou Mac comme la preuve d'une autre architecture.
- Une impossibilité de contrôler l'état de l'installation existante bloque la mise à jour ; préserver la configuration jusqu'à validation. Ne pas écraser les données ou modifier les privilèges pour satisfaire un contrôle.
- Une migration majeure du moteur demande une fenêtre maîtrisée et une restauration vérifiée. Préserver le stockage et les données de l'installation existante ; ne pas cumuler implicitement une migration de moteur et de magasin d'images. [Continuité Docker](https://docs.docker.com/engine/daemon/live-restore/) · [Stockage containerd](https://docs.docker.com/engine/storage/containerd/).
- Le Dockerfile Swarm reste basé sur Rust 1.96 ; la chaîne Rust 1.101.0 vérifiée séparément ne qualifie pas une nouvelle image. Distinguer installation du moteur, construction de l'image et qualification de l'application.

Voir [INSTALL](../INSTALL.md) et [FRESH-INSTALL](FRESH-INSTALL.md). Cette matrice ne prétend pas fournir des installateurs natifs Windows/macOS ou des résultats de recette.
