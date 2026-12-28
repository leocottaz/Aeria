# Nouveautés

Notes de chaque version, de la plus récente à la plus ancienne. À la publication d'un tag `vX.Y.Z`, la section
`## X.Y.Z` devient le texte de la release GitHub, et l'écran « Nouveautés » d'Aeria en affiche les lignes `- …`
(une ligne = une nouveauté, en texte simple). Un tag de test `vX.Y.Z-devN` prend la section `## X.Y.Z-devN` si elle
existe, sinon celle de `## X.Y.Z`.

Grosse version : lui ajouter aussi une animation (`src/ui/film/`, entrée dans `FILMS` avec le numéro final). Aeria la joue à
la place du texte, qui reste derrière « Lire le détail ». Elle ne se lance jamais sur une version `-devN`.

Les versions 1.4.0 et précédentes (version C++) : voir les
[releases GitHub](https://github.com/leocottaz/Aeria/releases).

## 2.7.0

**Nouveautés :**
- Codes reçus sur le téléphone : un code arrivé par SMS ou WhatsApp s'affiche dans la pastille du PC, prêt à copier
- Notifications du téléphone sur le PC : choisis les applis, elles s'affichent quand tu n'utilises pas le téléphone
- Fermer une notification sur le PC l'efface du téléphone, et inversement
- Tout est désactivé au départ : sur le téléphone, Réglages › Notifications sur le PC. Pour lire les codes des SMS depuis Android 15, Aeria doit être l'assistant du téléphone

**Sécurité :**
- Notifications et codes sont chiffrés de bout en bout et jamais enregistrés ; un code copié est effacé du presse-papiers après 2 minutes

## 2.6.3

- Aeria à été entièrement refactorisé pour simplifier le travail du développeur

## 2.6.2

**Nouveautés :**
- Changer le mot de passe du compte (Réglages › Compte) : tes données sont rechiffrées et tes autres appareils déconnectés, utile après une perte ou un vol
- Un mode qui ouvre un programme ou un fichier prévient quand le téléphone peut le démarrer

**Sécurité :**
- Amis : la clé qu'ils reçoivent n'a plus aucun lien avec ton mot de passe. Le changement est automatique ; un ami qui n'a pas encore cette version verra « Sa clé a changé » jusqu'à sa mise à jour
- Android : Aeria demande confirmation avant de jumeler le téléphone à un compte, et n'accepte que son propre serveur
- Android : l'accès au compte ne part plus dans la sauvegarde Google
- Fichiers reçus : ils gardent la marque « venu d'Internet » de Windows, et les noms trompeurs sont corrigés
- Le dock ne lance pas les programmes trouvés par la recherche, même sous une extension peu connue

**Ajustements :**
- Synchro : bien moins de données et de connexions, et un historique qui ne grossit plus sans fin
- Synchro : si le serveur refuse un changement, Réglages › Compte dit pourquoi

## 2.6.1

**Ajustements :**
- Nouveau logo : l'orbe du dock et son halo, sur PC comme sur téléphone

**Bugs résolus :**
- Fichiers entre PC et téléphone : l'envoi démarre plus vite, et le téléphone l'affiche dès le début

## 2.6.0

**Nouveautés :**
- Android, nouvelle apparence : l'appli ressemble maintenant au dock, en clair comme en sombre. Un écran « Aujourd'hui » réunit rappels, tâches, notes récentes et PC ; glisse une ligne sur le côté pour la terminer ou la supprimer (avec « Annuler »), et cherche dans tes notes.
- Batterie du téléphone : quand tu es sur le PC, le dock te prévient discrètement à 20 %, puis par une alerte avec un son à 10 %. Rien si le téléphone est en charge ; réglable dans Réglages › Notifications. Demande la synchro et l'appli Android à jour.
- Android, « Ajouter à Aeria » : depuis le menu Partager de n'importe quelle appli, un texte ou un lien devient une tâche, un rappel ou une note en deux appuis. Les fichiers partent toujours au PC.
- Android, « Mon PC » : l'icône d'écran en haut de l'appli verrouille le PC, démarre ou arrête un de ses modes, et dit s'il a répondu. Se coupe sur le PC dans Réglages › Compte › « Obéir au téléphone ».
- Fichiers entre PC et téléphone : quand les deux sont allumés et connectés, ils passent en direct, chiffrés, sans rester sur le serveur, jusqu'à 1 Go. Sinon, le serveur les garde comme avant, jusqu'à 100 Mo.

**Ajustements :**
- Android : « Se déconnecter » retire aussi le téléphone de la liste des appareils du compte, dès qu'il a du réseau.

## 2.5.0

**Nouveautés :**
- Toc toc (Windows et Linux) : choisis un pseudo et une photo dans Réglages › Compte, ajoute tes amis par leur pseudo ou leur code, et toque chez eux d'un clic. Ils répondent « OK », « 5 min » ou « Pas dispo » depuis leur dock, au son de deux petits coups.
- Fichiers entre amis : glisse un fichier sur le dock et lâche-le sur la carte d'un ami. S'il accepte, le fichier passe en direct, chiffré, sans être gardé sur le serveur ; l'envoi reprend après une coupure. 20 fichiers à la fois, 1 Go chacun, 2 Go en tout.
- Ta photo de profil fait partie de ton compte : tu la retrouves sur tous tes PC, et tes amis la voient. Comme les messages, elle est chiffrée ; le serveur ne peut pas la voir.

## 2.4.2

**Nouveautés :**
- Les grosses mises à jour s'annoncent maintenant par une animation, directement dans le dock ; la première présente « Dis-le, c'est écrit ». « Lire le détail » montre le texte complet, et Réglages › Système permet de revoir la dernière.

## 2.4.0

**Nouveautés :**
- Dis-le, c'est écrit (Windows et Linux ; sous Wayland, seulement dans les applis X11) : dans n'importe quelle appli, maintiens Ctrl droit (ou Alt Gr, ou Ctrl gauche, au choix), dis ce que tu veux (« dis à Paul que j'aurai du retard ») et relâche : le texte s'écrit au curseur. Avec un texte sélectionné, « plus court et sans fautes » le remplace. « Annuler » et « Refaire » restent quelques secondes en haut de l'écran. À activer dans Réglages › Voix ; il faut une clé Groq (gratuite) pour transcrire ta voix. Le texte est rédigé par Groq ou, au choix, par Claude Code (Haiku) avec ton abonnement. Rien ne part tant que tu ne tiens pas la touche.

## 2.3.1

**Ajustements :**
- Quand tu copies, les rendez-vous sont reconnus bien plus souvent : « Réunion à 14h », « Dentiste mardi », « ce soir à 20h », « 20h30-22h », « mardi 29 à 14h », même au milieu d'un long message.
- Les adresses aussi : sans code postal (« 12 rue des Lilas »), sans numéro (« Place Bellecour, 69002 Lyon »), dans une phrase, ou en Belgique et en Suisse.
- Les rappels comprennent plus d'écritures : « 14 heures 30 », « le 5 à 14h », « du 4 au 8 janvier », « 12.01.2027 ».

## 2.3.0

**Nouveautés :**
- Sur le téléphone, ce que tu envoies du PC (fichiers, liens, numéros, rappels) arrive tout de suite, même appli fermée. Android affiche pour cela une notification permanente, que tu peux masquer ; à couper dans les réglages de l'appli, carte Synchro.

## 2.2.1

**Nouveautés :**
- Paroles mot par mot : quand la source le permet, chaque mot s'éclaire au moment où il est chanté.
- Un rappel qui a sonné reste affiché en haut de l'écran, avec son texte et son heure, au lieu d'une simple cloche : « Fait » ou « +10 min » sans ouvrir le dock. Pareil pour un minuteur terminé.
- Quand tu copies quelque chose, Aeria peut proposer la suite en haut de l'écran (Windows) : créer le rappel d'un rendez-vous, envoyer un lien au téléphone, appeler un numéro ou lui écrire (« 06… », « +33… » et les autres indicatifs), ouvrir l'itinéraire vers une adresse, donner le résultat d'un calcul (« 1249 x 0,85 »), traduire ou résumer un texte. À activer dans Réglages › Notifications ; tout est reconnu sur ton PC et rien ne part sans ton clic. Pour les liens et les numéros, l'appli Android doit être à jour.
- Les rappels comprennent les jours et les dates : « mardi à 14h », « le 29 décembre », « 15/03/2027 ».
- Nouvelle page Réglages › Notifications : le son, l'alerte qui reste affichée (à couper si tu préfères la cloche) et les notifications des autres applis, au même endroit.

**Bugs résolus :**
- Des balises techniques (« {agent:v1} », « <00:16.74> ») s'affichaient au milieu des paroles.


## 2.1.0
**Nouveautés :**
- Réglages › Appareils montre les appareils connectés à ton compte et permet d'en retirer un (téléphone perdu, ancien PC).
- Nouvelle étagère (Windows) : glisse des fichiers en haut de l'écran, ils restent dans le dock, puis glisse-les où tu veux. Les originaux ne bougent pas.
- Un rappel se modifie : le crayon recharge son texte, sa date et sa répétition dans la saisie, puis « Enregistrer ».
- Envoyer un fichier au téléphone : glisse-le sur Aeria et dépose-le sur « Envoyer au téléphone » (synchro activée, 100 Mo au plus). Il passe chiffré par le serveur et arrive dans Téléchargements/Aeria ; l'appli Android doit être à jour.
- Et dans l'autre sens : sur le téléphone, « Partager » puis « Envoyer au PC ». Le fichier arrive dans Téléchargements/Aeria, et sur l'étagère sous Windows.

**Ajustements :**
- Désactiver la synchro retire aussi ce PC de ton compte : il faut se reconnecter pour y avoir de nouveau accès.
- L'écran des modes est plus simple : une liste courte, puis une page par mode qui ne montre que ce que tu as réglé.
- L'écran des nouveautés n'affiche que ce qui a changé depuis la version que tu avais avant.

**Bugs résolus :**
- Dans un mode, le bouton « Ajouter » n'ajoutait pas l'appli dont on avait écrit le nom.
- Cliquer sur le titre ou l'artiste dans la barre ouvre l'onglet Musique, plus seulement la pochette.
- Les textes et icônes colorés (« Nouveau mode », « Ajouter une action »…) restent lisibles quand Aeria prend les couleurs de la pochette.

## 2.0.3

**Nouveautés :**
- Sous Windows, la voix peut passer en ligne (Réglages › Voix › « En ligne (Groq) ») : « Aeria » est reconnu par Windows et la phrase est transcrite par Groq, plus juste et plus rapide, sans modèle à télécharger (clé Groq du mode Gratuit nécessaire).
- La source de musique « Spotify » suit aussi Spotifast.

**Ajustements :**
- L'affichage des changelogs à été ajusté pour être plus compréhensible

**Bugs résolus :**
- La fluidité à été améliorée sur Linux
- Un rappel supprimé pouvait réapparaître quand il sonnait sur un autre appareil synchronisé.

## 2.0.2

**Nouveautés :**
- Sur le téléphone, les notes ont la même mise en forme que sur le PC : gras, italique, souligné, barré, surligné, titres, listes, cases à cocher, citation et thème de fond.
- Sous Linux, Aeria se met à jour tout seul : « Mettre à jour » télécharge la nouvelle version, la vérifie, la met en place et relance le dock (paquet .deb : le mot de passe est demandé).

**Bugs résolus :**
- Utilisation anormale du CPU sur certains mouvements.
- Android désactivait le rôle d'assistant d'Aeria.
- Le modèle local n'arrivait parfois pas à ouvrir une application.

## 2.0.1

- Aeria possède désormais une version téléphone automatiquement synchronisée avec la version PC.
- Aeria prend maintenant en charge Spotify en source de musique.
- Les notes peuvent maintenant être rangées dans des dossiers : bouton « Dossier » dans Notes, puis le bouton dossier d'une note pour la ranger.

## 2.0.0

- Aeria a été entièrement réécrite en Rust : elle n'utilise plus WebView2 et consomme beaucoup moins de mémoire :

|  | Avant | Maintenant |
| --- | --- | --- |
| CPU | ~10-15% | **~5%** |
| RAM | ~130-350 Mo | **~20 Mo** |

*Vos paramètres sont restés les mêmes et ont été migrés vers la nouvelle version Rust*

- Une nouvelle option « Accepter les versions de développement » (Réglages › Système) permet de recevoir les préversions de test.
- Linux : Aeria est disponible en paquet .deb et en archive.
