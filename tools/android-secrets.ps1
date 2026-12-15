# Copie dans le presse-papiers, l'un après l'autre, les deux secrets GitHub qui signent l'APK des releases :
# ANDROID_KEYSTORE (la clé, en base64) et ANDROID_KEYSTORE_PASSWORD. À coller dans
# GitHub › dépôt › Settings › Secrets and variables › Actions › New repository secret.
# Rien n'est affiché à l'écran. La clé reste dans %USERPROFILE%\Android (à sauvegarder : la perdre empêche
# toute mise à jour des téléphones).
$props = "$env:USERPROFILE\Android\aeria-release.properties"
if (-not (Test-Path $props)) { throw "Introuvable : $props" }
$p = @{}
Get-Content $props | Where-Object { $_ -match '^\s*([^#=]+)=(.*)$' } | ForEach-Object { $p[$Matches[1].Trim()] = $Matches[2].Trim() }
Start-Process "https://github.com/leocottaz/Aeria/settings/secrets/actions/new"
Set-Clipboard -Value ([Convert]::ToBase64String([IO.File]::ReadAllBytes($p.storeFile)))
Read-Host "1/2 : nom ANDROID_KEYSTORE, colle la valeur (Ctrl+V), enregistre, puis Entrée ici"
Set-Clipboard -Value $p.storePassword
Read-Host "2/2 : nom ANDROID_KEYSTORE_PASSWORD, colle la valeur, enregistre, puis Entrée ici"
Set-Clipboard -Value " "
"Terminé. Presse-papiers vidé."
