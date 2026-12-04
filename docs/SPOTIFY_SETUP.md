# Spotify setup

## What you need

1. **Spotify Premium.** Spotify only lets apps control playback for Premium
   accounts.
2. **The Spotify app**, signed in, on this computer or on another device
   (phone, speaker). Ember opens the desktop app for you when you press Play.
   - macOS: <https://www.spotify.com/download/>
   - Fedora: `flatpak install flathub com.spotify.Client`
   - Windows: `winget install --id Spotify.Spotify` (in a normal, not admin, PowerShell)
3. **Your own client ID** (below). Without one, Ember uses a client ID shared
   with many other apps, which Spotify rate-limits so heavily that sign-in
   often fails with "slow down". Ember's first screen walks you through it.

## How sign-in works

Ember uses the OAuth 2.0 authorization code flow with PKCE: it opens
Spotify's own page in your browser, you approve there, and Spotify redirects
to `http://127.0.0.1:5588/login`, a tiny listener inside Ember that only runs
during sign-in. Your password never passes through Ember, and there is no
client secret in the app.

Ember saves the resulting tokens in `token.json` in its data folder
(`~/.local/share/ember` on Linux, `~/Library/Application Support/app.Ember.Ember`
on macOS, `%LOCALAPPDATA%\Ember\Ember\data` on Windows), readable only by you, and refreshes them automatically.
**Sign out** deletes them.

## Create your own client ID (2 minutes)

1. Go to <https://developer.spotify.com/dashboard> and log in.
2. Click **Create app**.
   - **App name / description:** anything, e.g. "Ember".
   - **Redirect URI:** `http://127.0.0.1:5588/login`, exactly (`127.0.0.1`, not `localhost`). Click **Add**.
   - **Which API/SDKs are you planning to use:** tick **Web API**.
3. Accept the terms and **Save**. On the app page, open **Settings** and
   copy the **Client ID** (32 characters). You don't need the client secret.
4. While the app is in development mode, only users listed under
   **User Management** can sign in. Add the email of your Spotify account.
5. In Ember, on the sign-in screen, press `i`, paste the ID and press
   `enter`, then press `enter` again to sign in.

Ember remembers the ID (file `client_id` in the data folder). Saving an empty
ID switches back to the default. Changing the ID signs you out, because a sign-in belongs to the
client ID it was made with.

You can also set it with an environment variable, which takes priority:

```sh
EMBER_SPOTIFY_CLIENT_ID=your_client_id cargo run --release
```
