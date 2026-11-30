# Spotify setup

## What you need

1. **A Spotify Premium account.** Ember plays audio through librespot, and
   Spotify only allows that for Premium accounts. A free account can sign in,
   but Ember will show "Ember needs a Spotify Premium account".
2. **Nothing else.** Ember signs in with the public desktop client ID that
   librespot uses, so there is no developer app to create and no config file
   to write.

Sign-in uses the OAuth 2.0 authorization code flow with PKCE: Ember opens
Spotify's own page in your browser, you approve there, and Spotify redirects to
`http://127.0.0.1:5588/login`, a tiny listener inside Ember that only runs
during sign-in. Your password never passes through Ember, and there is no
client secret in the app.

After the first sign-in, librespot stores a reusable login token in Ember's
data folder (`credentials.json`), so later launches connect without the
browser. **Sign out** deletes it.

## Optional: use your own Spotify client ID

You only need this if you want Ember to sign in as your own registered app,
for example to see it in your Spotify developer dashboard. Spotify limits
what third-party client IDs may do with librespot, so if playback fails with
your own ID, remove the variable to go back to the default.

1. Go to <https://developer.spotify.com/dashboard> and log in.
2. Click **Create app**.
   - **App name / description:** anything, e.g. "Ember".
   - **Redirect URI:** `http://127.0.0.1:5588/login` (exactly this: `127.0.0.1`, not `localhost`).
   - **Which API/SDKs:** tick **Web API** and **Web Playback SDK**.
3. Save, open the app's **Settings**, and copy the **Client ID**
   (32 characters). You don't need the client secret.
4. While the app is in development mode, Spotify only lets users you add
   under **User Management** sign in. Add your own Spotify account email there.
5. Start Ember with the ID:

   ```sh
   EMBER_SPOTIFY_CLIENT_ID=your_client_id cargo run --release
   ```

   The sign-in screen then says "Using your own Spotify client ID". A value
   that isn't 32 hex characters is ignored and the default is used.

If you switch client IDs, press **Sign out** first so the saved login from the
other ID is cleared.
