# Confidentialité

Aeria est un projet personnel et open source. Il ne contient ni publicité, ni statistiques d'usage, ni traceur.

## Sans synchro : tout reste chez toi

Tes tâches, rappels, notes, modes et réglages sont enregistrés seulement sur ton appareil :

- Windows : `%APPDATA%\Aeria` et `%LOCALAPPDATA%\Aeria` ;
- Linux : `~/.local/share/Aeria` et `~/.config/Aeria` ;
- Android : dans l'appli.

Tes clés API restent sur l'appareil, chiffrées (DPAPI sous Windows, fichier lisible par toi seul sous Linux).

## Avec la synchro (compte Aeria)

Pour retrouver tes données sur ton PC et ton téléphone, tu peux créer un compte. Il passe par un serveur relais
hébergé par l'auteur du projet (`aeria.leocottaz.fr`).

**Ce que le serveur garde :**

- ton adresse e-mail, qui sert d'identifiant ;
- une empreinte de preuve de connexion. Ton mot de passe ne quitte jamais tes appareils ;
- la liste de tes appareils : leur nom (« pc » ou le modèle du téléphone) et leur date d'ajout ;
- la date de création du compte et celle de la dernière activité ;
- tes données, **chiffrées de bout en bout** (ChaCha20-Poly1305). La clé est tirée de ton mot de passe sur tes
  appareils et n'est jamais envoyée : le serveur ne peut pas lire tes tâches, rappels, notes ou messages.

**Notifications du téléphone et codes reçus** (désactivé par défaut, à activer sur le téléphone) : le téléphone envoie
à tes PC les notifications des applis que tu as choisies, et les codes reçus par SMS ou WhatsApp. Elles sont
chiffrées de bout en bout, comme le reste, et le serveur les garde **en mémoire, deux minutes au plus**, sans jamais les écrire. Tes appareils ne
les enregistrent pas non plus. Un code copié ne va pas dans l'historique de Windows, et il est effacé du
presse-papiers après deux minutes. Sous Linux, il est seulement marqué comme confidentiel : à ton gestionnaire de
presse-papiers de le respecter.

**Ce qu'il ne garde pas :**

- ni journal des connexions ;
- ni ton mot de passe, ni la clé de chiffrement.

Il garde seulement en mémoire, une heure au plus, l'adresse IP des créations de compte et les échecs de connexion,
pour bloquer les abus.

**Tes droits :** si tu désactives la synchro, tes données restent sur tes appareils. Pour faire effacer ton compte
et tout ce qu'il contient du serveur, demande-le à l'auteur, depuis la page GitHub du projet. Le mot de passe ne
peut pas être réinitialisé : s'il est perdu, les données du serveur deviennent illisibles, pour tout le monde.

Le serveur n'est pas un service commercial. Il est fourni tel quel, sans garantie de disponibilité. Garde donc
tes données importantes sur tes appareils.

## Services tiers, seulement quand tu les utilises

| Service | Quand | Ce qui part |
| --- | --- | --- |
| Claude Code (`claude`, sur ton PC) | mode « Abonnement Pro », chat du téléphone ; « Dis-le, c'est écrit » si tu l'as choisi pour rédiger | ta question et le contexte utile (tâches, rappels…), ou la consigne et le texte sélectionné, avec ton compte Claude |
| Anthropic, OpenAI, Google Gemini, Groq | mode « Clé API » ou « Gratuit » | ta question, le contexte utile, les fichiers ou l'image d'écran que tu joins, avec ta propre clé |
| Groq | « Dis-le, c'est écrit » (désactivé par défaut), quand tu maintiens la touche choisie | l'enregistrement de ta consigne, avec ta propre clé ; la consigne transcrite et le texte sélectionné aussi, sauf si tu as choisi Claude Code pour rédiger |
| LRCLIB, lrcmux | paroles affichées | le titre, l'artiste et la durée du morceau en cours |
| GitHub | mises à jour (PC et Android) | une simple demande de la liste des versions |
| Hugging Face | téléchargement d'un modèle de voix ou d'un modèle du téléphone | une simple demande de téléchargement |

Ces services ont leurs propres règles de confidentialité. La commande vocale (whisper.cpp) et le modèle installé
sur le téléphone fonctionnent **sans connexion** : ta voix et tes questions restent sur l'appareil.

## Autorisations du téléphone

| Autorisation | Pourquoi |
| --- | --- |
| Micro | dictée dans le panneau d'assistant |
| Contacts | trouver un numéro quand tu demandes d'appeler ou d'écrire à quelqu'un, sur le téléphone seulement |
| Notifications, alarmes exactes | rappels à l'heure |
| Accès aux notifications | montrer sur le PC celles que tu as choisies, et y repérer les codes reçus par SMS ou WhatsApp. Android donne accès à toutes : Aeria trie sur le téléphone, et n'envoie que ce que tu as demandé |
| Notifications sensibles | lire les codes des SMS, qu'Android 15 et plus masquent aux applis ; accordé seulement si Aeria est l'assistant du téléphone |
| Service au premier plan, batterie sans restriction | garder la connexion au serveur relais pour recevoir tout de suite ce que tu envoies du PC (à couper dans les réglages) |
| Installer des applis | mises à jour d'Aeria depuis GitHub |
| Texte de l'écran | seulement quand tu ouvres l'assistant, pour qu'il voie ce que tu regardes |
