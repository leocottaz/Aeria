# Relais de synchro d'Aeria

Petit serveur qui fait passer les changements entre les docks PC et l'appli Android. Chacun crée son compte
(e-mail + mot de passe) depuis Aeria ; un compte = un espace, qui garde un journal de blocs **chiffrés de bout
en bout** : le serveur n'a pas la clé et ne peut pas les lire.

- Code : `src/main.rs` (Rust ; dépend de `serde_json` et des règles communes de `../core`). Tests : `cargo test` (Linux).
- Déploiement : `deploy/` (service systemd, bloc Caddy, `deploy.sh` pour une mise à jour ; il ne copie que le binaire :
  si `aeria-relay.service` a changé, le copier dans `/etc/systemd/system/` puis `systemctl daemon-reload`).
- Sur le VPS : binaire `/opt/aeria-relay/aeria-relay`, utilisateur `aeria`, données `/home/aeria/sync/data`,
  réglages `/etc/aeria-relay.env` (lisible par root seul), écoute sur `127.0.0.1:8480`, servi par Caddy sur
  `https://aeria.leocottaz.fr/v1/…`.

## Réglages (variables d'environnement)

| Variable | Rôle | Défaut |
|---|---|---|
| `AERIA_RELAY_ADDR` | adresse d'écoute | `127.0.0.1:8480` |
| `AERIA_RELAY_DATA` | dossier des données | `data` |
| `AERIA_RELAY_MAX_ACCOUNTS` | nombre de comptes au plus | `500` |

## Administration (sur le VPS)

```sh
sudo aeria-relay admin list                  # comptes : appareils, taille, création, dernière activité
sudo aeria-relay admin revoke ami@exemple.fr  # coupe l'accès : appareils déconnectés, connexion et recréation refusées
sudo aeria-relay admin allow ami@exemple.fr   # rend l'accès (il faut se reconnecter)
sudo aeria-relay admin delete ami@exemple.fr --oui   # efface le compte et ses données
```

La commande parle au relais en marche (il garde l'état en mémoire). Elle s'authentifie avec la clé
`<données>/admin.key`, créée au premier lancement ; les routes `/v1/admin/…` ne répondent qu'aux connexions
locales qui ne passent pas par Caddy (pas d'en-tête `X-Forwarded-For`).

## Protocole

Les requêtes d'un appareil portent `Authorization: Bearer <jeton>` ; corps et réponses en JSON.

| Requête | Jeton | Réponse |
|---|---|---|
| `POST /v1/accounts` `{"email","auth","name"}` | aucun | `{"space", "token"}` : nouveau compte et jeton du premier appareil |
| `POST /v1/login` `{"email","auth","name"}` | aucun | `{"space", "token"}` : jeton d'un nouvel appareil du compte ; `friends` en plus si le mot de passe a déjà changé |
| `POST /v1/rekey` `{"auth","new","upto","blobs","friends"}` | appareil | `{"token"}` : nouveau mot de passe, journal remplacé par `blobs` (nouvelle clé) ; tous les anciens jetons sont refusés. 409 si `upto` n'est plus le dernier numéro |
| `POST /v1/devices` `{"name"}` | appareil | `{"token"}` : jeton d'un nouvel appareil du même espace |
| `GET /v1/devices` | appareil | `{"devices": [{"id","name","created","self"}]}` |
| `DELETE /v1/devices/<id>` | appareil | retire un appareil (téléphone perdu) |
| `POST /v1/changes` `{"blob"}` | appareil | `{"seq"}` : bloc ajouté au journal |
| `GET /v1/changes?since=N&wait=S` | appareil | `{"items": [{"seq","dev","blob","t"}], "last"}` (`t` : heure de réception) ; attend jusqu'à `S` s (300 au plus) s'il n'y a rien après `N`. Avec des blocs, `log` = taille du journal en octets |
| `DELETE /v1/changes?upto=N` | appareil | `{"ok"}` : efface les blocs jusqu'à `N` (jamais le dernier) |
| `POST /v1/live` `{"blob"}` | appareil | `{"n","here"}` : bloc éphémère pour les autres appareils (16 Kio au plus) ; `here` = l'un d'eux écoute |
| `POST /v1/files/<id>/<n>` (octets) | appareil | `{"ok"}` : morceau `n` (0 à 63) d'un fichier pour le téléphone |
| `GET /v1/files/<id>/<n>` | appareil | les octets du morceau |
| `DELETE /v1/files/<id>` | appareil | efface le fichier |
| `PUT /v1/profile` `{"pseudo","key"}` | appareil | `{"ok"}` : pseudo unique (3 à 20 : `a-z 0-9 _`, un changement par jour) et clé publique |
| `PUT /v1/profile` avec aussi `{"was","seal","proofs"}` | appareil | remplace la clé publique `was` ; `seal` = départ des clés, chiffré ; `proofs` = `{uid: preuve}` pour chaque ami et demande reçue (409 s'il en manque). Sans `was`, la clé déjà publiée reste |
| `POST /v1/friends` `{"pseudo"}` | appareil | `{"uid","pseudo","key"}` : demande d'ami, par le pseudo exact |
| `POST /v1/friends/<uid>/accept` (ou `refuse`, `block`, `unblock`) | appareil | `{"ok"}` |
| `DELETE /v1/friends/<uid>` | appareil | retire un ami, ou annule une demande envoyée |
| `POST /v1/mail/<uid>` `{"blob"}` | appareil | `{"id"}` : message chiffré pour un ami (32 Kio au plus) |
| `DELETE /v1/mail/<id>` | appareil | message traité : effacé pour tous les appareils du compte |
| `POST /v1/pass/<id>` `{"uid","next"}` | appareil | fichier d'un ami accepté : ouvre le passage, à partir du morceau `next` ; `ahead` = morceaux gardés d'avance |
| `GET /v1/pass/<id>?wait=S` | appareil | expéditeur : `{"want","free"}`, le premier morceau à déposer (`null` : pas de place), et tous ceux qui peuvent l'être en même temps |
| `POST /v1/pass/<id>/<n>` (octets) | appareil | expéditeur : dépose le morceau `n` ; même réponse |
| `GET /v1/pass/<id>/<n>?wait=S&have=H` | appareil | destinataire : les octets du morceau ; efface ceux d'avant `H` (sans `have` : d'avant `n`) |
| `DELETE /v1/pass/<id>` | appareil | l'un ou l'autre : terminé ou annulé |
| `GET /v1/health` | aucun | `{"ok": true}` |

Le serveur ne garde que l'empreinte SHA-256 des jetons. Limites : 8 Mio par requête (64 Kio sans jeton connu), 4 Mio par
réponse (la suite vient à la requête suivante), 256 Mio par espace (5 Gio en tout), 3000 blocs par espace en 10 minutes, 16 appareils par espace, 300 Mio de fichiers en attente
par espace (5 Gio en tout, gardés 7 jours), 3 comptes créés par heure
et par adresse IP, par quart d'heure 10 connexions ratées par adresse IP et compte, 40 par
adresse IP, 200 par compte. Quand la moitié de la place commune est prise, chaque compte n'a plus droit qu'à une petite
part : 101 Mio de fichiers en attente, 2 morceaux en mémoire par passage direct.

Au-delà de 128 connexions par adresse IP (réseau /64 en IPv6) : 429. Au-delà de 64 Mio de requêtes et réponses en cours
par espace, ou 224 Mio en tout : 503, à réessayer. Une requête trop lente (moins de 16 Kio/s environ) est coupée.

### Journaux et pannes

Chaque espace a son fichier `<espace>.log`, une ligne JSON par bloc ; en mémoire, le relais ne garde que la place de chaque
ligne. Une dernière ligne coupée (arrêt brutal, disque plein) est retirée au démarrage ou à l'écriture suivante : l'appareil
n'avait pas eu de réponse, il renvoie son bloc. Si `accounts.json`, `devices.json` ou `social.json` est abîmé, le relais
refuse de démarrer (`journalctl -u aeria-relay` dit lequel) plutôt que de l'écraser : le réparer ou reprendre une sauvegarde.

### Journal résumé

Quand `log` dépasse 8 Mio (et le double du dernier résumé), un dock relit tout, garde le dernier état de chaque élément
(pierres tombales et sortes inconnues comprises), le renvoie en blocs ordinaires, puis efface ce qui précédait. Un
appareil en retard retrouve tout dans ce résumé ; les anciennes versions n'y voient que des changements comme les autres.
Au moindre bloc illisible, rien n'est effacé (`squash`, `src/relay.rs`).

### Canal éphémère

Pour ce qui ne doit pas rester : notifications et codes du téléphone (`src/live.rs`). Un appareil qui ajoute `&live=<n>` à
`GET /v1/changes` reçoit aussi, dès qu'il y en a, `live` : `{"n","items": [{"n","blob"}]}`, les blocs des **autres**
appareils du compte après le numéro `n` (`0` la première fois). Sans `live`, rien ne change pour les anciennes versions.

- **En mémoire seulement**, 2 minutes : ni journal, ni disque, ni trace. Un redémarrage du relais les perd.
- Même chiffrement qu'un bloc du journal, avec `<espace>:live` comme donnée associée : un bloc ne passe pas de l'un à l'autre.
- Contenu (`PhoneNotes.kt`) : `{"do": "note", "id", "t", "app", "pkg", "title", "text", "icon", "code", "hidden"}`, puis
  `{"do": "gone", "id", "t"}` si elle a disparu du téléphone ; du PC, `{"do": "close", "id", "t"}` pour l'y fermer. `t` est
  l'heure de l'appareil qui envoie : ne pas la comparer à la sienne (30 s d'écart vues), la garde de 2 minutes suffit.
- Le serveur voit l'heure et la taille, jamais le contenu.
- **Limites** : 50 blocs gardés par compte (le plus ancien sort), 300 envois en 10 minutes, 32 Mio en tout.
- Effacés aussi quand le mot de passe change ou que l'accès du compte est coupé.

### Amis (« Toc toc »)

Un appareil qui ajoute `&mail=<version>` à `GET /v1/changes` reçoit aussi, dès qu'elle change, la clé `social` :
`{"ver","uid","pseudo","key","friends","requests","sent","blocked","mail"}` (l'état complet, pas une différence ;
`mail=0` la première fois). Sans `mail`, rien ne change : le téléphone et les docks d'avant n'en savent rien.

- **Vu par le serveur** : les pseudos, qui est ami avec qui, l'heure et la taille des messages ; jamais leur contenu.
- **Discret** : un refus ou un blocage ne se voit pas chez l'autre, sa demande reste « envoyée ». Bloquer un ami le
  retire de sa liste, comme un simple retrait.
- **Limites** : 50 amis, 20 demandes par heure, 60 messages par ami en 10 minutes, 20 en attente par ami, 2 Mio par
  boîte, 7 jours de garde.
- **Clés** : X25519. Clé privée = PBKDF2(départ, `"aeria-amis-secret"`, 1 tour). Le départ est tiré au hasard et gardé
  par le relais, chiffré avec la clé de l'espace (`seal`, donnée associée `<espace>:amis`) : tous les PC du compte ont le même.
  Avant la 2.6.2, c'était la clé de l'espace elle-même : avec la clé publique et l'e-mail, on pouvait essayer des mots de
  passe hors ligne. Au premier lancement, un dock à jour la remplace (`Account::renew`) ; chaque ami reçoit une preuve
  chiffrée par l'ancienne clé (`proof`) et accepte la nouvelle sans rien faire. Un ami pas encore à jour voit « Sa clé a
  changé » jusqu'à sa mise à jour. Clé commune = PBKDF2(secret partagé, `"aeria-amis-commun"` ‖ les deux clés publiques, la plus
  petite d'abord, 1 tour). Message = même format qu'un bloc, donnée associée `<clé de l'expéditeur>><clé du destinataire>`.
- **Données** : `social.json` et `mail/<espace>.json`. Si `social.json` est abîmé, le relais refuse de démarrer
  plutôt que d'écraser les amis de tout le monde.

**Fichiers entre amis** (`src/pass.rs`) : rien n'est écrit sur le disque. La proposition (noms, tailles, clé tirée au
hasard) est un message chiffré ; tant que l'autre n'a pas ouvert le passage, rien ne part. Ensuite 8 morceaux de 2 Mio
d'avance au plus, 128 Mio en mémoire en tout, 5 passages ouverts par compte. Sans nouvelles du destinataire pendant
2 minutes, le passage se ferme ; il le rouvre là où il en était.

Code : `src/social.rs` (serveur), `src/friends.rs` (dock). Essai complet : voir `echange_par_un_vrai_relais`.

### Mot de passe

Il ne quitte jamais l'appareil, qui en tire deux valeurs par PBKDF2-HMAC-SHA256 (200 000 tours, 32 octets ;
e-mail en minuscules, sans espaces autour) :

- `auth` = hex(PBKDF2(mot de passe, `"aeria-sync-auth:" + e-mail`)) : preuve de connexion, envoyée. Le serveur
  garde un sel aléatoire et SHA-256(sel + auth).
- clé de l'espace = PBKDF2(mot de passe, `"aeria-sync-key:" + e-mail`) : gardée sur l'appareil.

Le serveur ne peut donc pas tirer la clé de ce qu'il reçoit. Revers : un mot de passe oublié ne se réinitialise
pas (les données restent sur les appareils, mais celles du serveur ne sont plus lisibles).

**Changement** (`change_key`, `src/relay.rs`) : le dock relit tout, rechiffre avec la nouvelle clé et envoie le tout d'un
coup (7 Mio au plus). Les clés d'amis ne changent pas : `friends` est leur départ, chiffré avec la nouvelle clé. Un dock
d'avant la 2.6.2 ne le lit pas : ses amis ne marchent plus jusqu'à sa mise à jour, sans gêner les autres PC.

## Contenu d'un bloc (côté appareils)

`blob` = base64( nonce (12 octets) ‖ ChaCha20-Poly1305(clé de l'espace, nonce, texte, donnée associée = id de l'espace) ).

Texte clair : `{"dev": "pc", "changes": [{"k": "todos", "id": "…", "t": 1734…, "d": {…} | null}]}`

- `k` : `todos`, `reminders`, `notes`, `noteFolders`, `modes`, `phoneChat` (questions du téléphone et réponses du PC), `phoneFiles` et `pcFiles` (fichiers à prendre par le téléphone, par un PC), `phoneLinks` (liens, numéros et adresses à montrer sur le téléphone), `phoneLow` (téléphone presque déchargé, tant qu'il n'est pas branché), `pcOrders` (ordres du téléphone : verrouiller, démarrer ou arrêter un mode ; retirés par le PC qui les exécute), `pcs` (les PC du compte et leur mode en cours), `direct` (gros fichiers en route entre PC et téléphone, voir plus bas), `faces` (photos de profil : la sienne et celles des amis, ignorées du téléphone), ou `settings` (alors `id` = nom du réglage et
  `d` = `{"v": valeur}` ; seuls `theme`, `accent` et `customInstr` passent).
- `t` : heure de la modification (ms). Le plus récent l'emporte, élément par élément ; à égalité, la plus grande
  empreinte. `d: null` = supprimé (pierre tombale, gardée pour qu'un appareil en retard ne fasse pas revenir
  l'élément).

### Fichiers envoyés au téléphone

Le PC dépose les morceaux (2 Mio avant chiffrement, 100 Mo par fichier), puis ajoute à `phoneFiles`
`{"id","name","size","parts","created","from"}`. Un morceau = nonce ‖ ChaCha20-Poly1305, donnée associée
`<espace>:<id>:<n>`. Le premier téléphone qui le prend le range dans Téléchargements/Aeria, puis le retire de la
liste et du serveur, qui ne connaît ni son nom ni son contenu.

Dans l'autre sens, le téléphone fait de même avec la liste `pcFiles` ; le premier PC qui le prend le range et l'efface.

### En direct, si les deux appareils sont là

Essayé d'abord, quelle que soit la taille (1 Go par fichier au plus) : rien n'est stocké. L'expéditeur annonce l'envoi dans la liste
`direct` (`{"id","to":"phone"|"pc","from","name","b","created"}`, `b` = fichiers et clé tirée au hasard). L'autre ouvre
le passage aussitôt : `POST /v1/pass/<id>` avec `{"own": true, "next": n}`. Ensuite, comme entre amis : le relais ne
garde que quelques morceaux en mémoire. Entre appareils d'un même compte, celui qui a ouvert reçoit et tous les autres
envoient ; un second qui voudrait ouvrir reçoit 409. À la fin, le destinataire écrit `state` (`done`, ou `error` et
`why`) et l'expéditeur retire l'annonce. Sans réponse en 8 secondes, le fichier
passe par `phoneFiles` ou `pcFiles` ; au-delà de 100 Mo, l'envoi est abandonné après une minute.

La clé de l'espace (32 octets) ne passe jamais par le serveur : chaque PC la recalcule du mot de passe, et elle
va au téléphone dans le QR code de jumelage (`aeria://pair#<base64url de {"h","s","t","k"}>`).

Code des appareils : `core/src/sync.rs` (règles, chiffrement, partagés), `src/relay.rs` (réseau du dock), `android/…/AeriaSync.kt`.

## À faire

- Connexion par e-mail sur Android (aujourd'hui : jumelage par QR code depuis un PC).
