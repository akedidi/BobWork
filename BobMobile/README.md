# BobMobile

BobMobile is the iOS and Android client for Bob Work. It can control Bob Shell on a Mac, or run an independent mobile agent that connects directly to IBM Bob.

In remote mode, the desktop remains the source of truth for conversations, projects, plugins, and permissions. The independent mobile workspace has its own conversations and files on the phone; it does not synchronize them with the Mac.

The mobile client is built separately from the macOS download. The [build instructions](#installation-and-development-from-scratch) cover iOS and Android, and the [iOS packaging instructions](#clean-ios-releases) explain device signing.

## Mobile workspace — iPhone first

The app opens directly in a conversation. Use the **Bob** workspace menu to choose **This iPhone** or **Bob Desktop**. Open the sidebar account settings to enter an IBM Bob API key, then save. **Test model access** makes an actual model request; a successful profile lookup alone is never displayed as a working model connection. Standard inference charges apply. Team and instance are detected from the account, or can be selected by entering their IDs.

The production model defaults to `premium-ide`, matching Bob Shell 2.0.7. The client explicitly identifies itself as `User-Agent: bob-mobile/0.1.0`. Live diagnostics found that the inference gateway returns a Cloudflare HTML 403 for generic or mixed-case identities such as `BobMobile/0.1.0`, while the same request with `bob-mobile/0.1.0` succeeds. The platform headers alone do not fix this rejection. Both Node and curl validate the server certificate successfully; no private certificate or disabled TLS verification is needed.

Start a conversation in Agent, Ask, or Plan mode. The app calls IBM directly, streams its response, runs supported tools on the phone, and returns the tool results to the model. The last selected workspace is restored at launch without contacting a Mac. The `bobmobile://mobile` app link also opens this workspace; it accepts no credentials, prompts, or files.

- Tools: activity plans, current time, directory listing, UTF-8 text reading, and text file creation/replacement.
- Each conversation has a separate file workspace. Absolute paths and parent traversal are rejected.
- File writes show the exact path and content for approval. Ask and Plan cannot write files.
- Attach text files up to 256 KiB, PDFs up to 20 MiB (first 60 pages / 80,000 extracted characters), and photos. iPhone extracts PDF text locally; scanned PDFs without text require OCR outside this version. Images are resized to at most 1536 pixels before being sent.
- Dictate messages using iOS speech recognition and read answers aloud. Speech, camera and photo access are requested only when used.
- Search, pin, archive, rename or delete chats in the sidebar. Edit and regenerate by creating a conversation branch, preserving the original. Preview or share generated files from their cards or the folder button.
- The API key is held in Expo SecureStore. Messages and file content used by the model are sent to IBM.
- History uses two alternating snapshots. Interrupted turns are recovered without replaying unfinished tools.
- Each request is limited to 12 model turns; context, file size, timeout, and cancellation are bounded.
- Moving the app to the background stops the current request. Keep it open while Bob works.

This is an independent implementation of the mobile agent loop, not an embedded copy of the Bob Shell CLI. It does not yet provide mobile IBM SSO, terminal commands, external programs, MCP servers, Mac projects/plugins, scheduled background work, or offline model inference. The shared interface supports iOS and Android; the native platforms must be validated separately.

Core tests: `npm run test:mobile-agent`. Delegation tests: `node --experimental-strip-types --test src/remote/*.test.mjs`. They include an actual local HTTP/SSE exchange with a controlled model fixture, tool execution, file persistence, restart recovery, denied approvals, read-only modes, and interrupted streams. This fixture does not validate IBM model availability.

For a live check using your own account, make `BOB_API_KEY` available to the process and run `node --experimental-strip-types scripts/check-mobile-agent-live.mjs`. Optional variables: `BOB_GATEWAY_URL`, `BOB_MODEL`, `BOB_TEAM_ID`, `BOB_INSTANCE_ID`. The check asks the IBM model to call the phone-compatible clock tool and reports whether it actually did. It never prints credentials or the profile response.

## Continuity and delegated work

Phone-local requests save streamed checkpoints and recover interrupted work without replaying unfinished tools. The activity journal includes plans and result status. Mobile projects support explicit, opt-in project memory.

Use **Long-running work** in the conversation options to send an explicit text request to a connected desktop. Receipts persist delivery and execution status and offer refresh, cancellation, and an explicit restart where available. Phone files, keys, connectors, and skills are not transferred.

The Mac must remain powered on, awake, connected, and running Bob Work. Closing its window is supported; quitting or restarting interrupts execution. Model calls use the desktop account and quotas. This does not provide hosted execution. Notifications with the phone closed and recovery through real network loss or Mac restart require live validation.

## Features

- Conversations, projects, and history synchronized from BobDesktop.
- Bob response and activity streaming through Server-Sent Events.
- Start, stop, resume, and approve tasks.
- Select authorized modes, plugins, skills, MCP servers, APIs, and databases.
- Attachments, voice messages, generated files, and HTML previews.
- Interactive maps, multiple points of interest, and routes.
- Opt-in current location that can be used as a route origin.
- Push notifications and unread-conversation indicators.
- Archived chat management.
- French, English, and Spanish user interface.

![BobMobile conversation list](docs/images/conversations.png)

## Architecture

```text
┌────────────────────────── Expo application ───────────────────────┐
│ App.tsx                                                           │
│ navigation across conversations, projects, activity, files,      │
│ and settings                                                      │
├───────────────────────────────────────────────────────────────────┤
│ Screens                           Components                       │
│ ChatScreen                       prompt / modals / maps            │
│ ConversationsScreen              WebView previews / Markdown      │
│ ProjectsScreen                   status bars / selectors          │
│ FilesScreen · SettingsScreen                                     │
├───────────────────────────┬───────────────────────────────────────┤
│ AppContext                │ BobApi                                │
│ session · memory cache    │ REST JSON · uploads · SSE             │
│ locale · network state    │ bearer token                          │
├───────────────────────────▼───────────────────────────────────────┤
│ SecureStore: link and token          Expo modules:                │
│ no local business database           location · audio · files     │
└───────────────────────────┬───────────────────────────────────────┘
                            │ HTTPS
                            ▼
                    BobDesktop remote API
                            │
                    SQLite · Bob Shell · MCP
```

### Conversation flow

```text
mobile prompt
    │ POST /conversations/:id/messages
    ▼
BobDesktop starts Bob Shell
    │ SSE events: text, activity, task, approval
    ▼
BobMobile updates the screen
    │ GET /messages and /sync
    ▼
final state reloaded from the Mac SQLite database
```

REST refreshes always reconcile the interface with the persistent state on the Mac. SSE events make updates immediate, but they are not a second source of truth.

## Maps and location

`kind: "bob-map"` results produced by desktop mapping tools are detected in persisted activities and displayed in a WebView map:

- Numbered red pins for places and points of interest.
- A/B markers for routes.
- A blue dot reserved exclusively for the current device location.
- Automatic route rendering and framing of every visible point.

Location is disabled by default. Enabling **Settings → Current Location** requests foreground system permission and sends the coordinate to the connected BobDesktop. Disabling it clears the desktop-side coordinate. The application never requests background location access.

## iPhone and Duo variants

Both apps use the same services and adapt to the current window. A window at least 640 × 420 points shows history beside the conversation; compact windows and large accessibility text use the drawer. The conversation subtree stays mounted during folding and rotation, preserving drafts and active work. Content width is limited on unfolded screens. Both orientations reserve the system safe areas and keep the composer above the keyboard.

- **Bob Mobile**, bundle `com.bobwork.mobile`: standard iPhone artifact.
- **Bob Mobile Duo**, bundle `com.bobwork.mobile.duo`: separate Duo artifact, with independent app data.

After Expo prebuild and CocoaPods installation, run `bash scripts/release-ios-variants.sh device` to build both native apps. `node scripts/package-ios-app.mjs input.app output.ipa [--duo]` checks and packages a device build, removing inherited signatures only from the packaging copy for LiveContainer import. The native generated project is controlled by `plugins/withMobileVariants.js`; direct builds can set `BOB_MOBILE_APP_IDENTIFIER`, `BOB_MOBILE_DISPLAY_NAME` and `BOB_MOBILE_VARIANT`.

For iOS UI tests, run `ruby scripts/prepare-ios-ui-tests.rb` after prebuild. The controlled model fixture is a separate test entry; production release verification rejects it. On Duo, set `TEST_RUNNER_BOB_MOBILE_BUNDLE_ID=com.bobwork.mobile.duo` for the test runner. Tests cover chat, file approvals, restart recovery, desktop pairing and draft preservation across rotation. Folding/unfolding is additionally checked on the dedicated Duo simulator.

## Connecting to BobDesktop

1. Open Bob Work on the Mac.
2. Go to **Settings → Remote Control**.
3. Enable Remote Control and wait until it is ready.
4. In BobMobile, open the **Bob** menu → **Connect a Desktop**. Scan the QR code shown on the Mac, or paste the existing secure link.
5. Check the displayed destination, then connect. Use the same workspace menu to return to the phone.

QR codes are generated locally by BobDesktop. Connection links are never sent to an external QR service. HTTPS is accepted for remote servers; plain HTTP is restricted to loopback and private/local networks.

The token is stored in the URL fragment, persisted through SecureStore, and sent as a bearer token. Disabling or recreating Remote Control revokes the previous link.

## Requirements

- Node.js 24 recommended.
- npm.
- Xcode and an iOS Simulator for iOS development on macOS.
- Android Studio for an Android emulator.
- A reachable BobDesktop instance for real end-to-end scenarios.

## Installation and development (From Scratch)

If you are setting up your macOS computer completely from scratch to build the mobile app:

1. **Apple Command Line Tools & Homebrew:**
   ```bash
   xcode-select --install
   /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
   ```

2. **Node.js, iOS/Android Tools:**
   ```bash
   brew install node watchman
   ```
   * Full Xcode (from the Mac App Store) is necessary for iOS development.
   * Android Studio is required if building for an Android Emulator.

3. **Install Dependencies and Start:**
   From the Git root:

   ```bash
   git clone https://github.com/akedidi/BobWork.git
   cd BobWork/BobMobile
   npm install

   # For iOS (Requires Xcode and iOS Simulator)
   npm run ios
   ```

Additional commands:

```bash
npm run ios       # generate/build native files and launch iOS
npm run android   # generate/build native files and launch Android
npm run web       # development web client
npm run mock      # local simulated server
```

Development-only automatic connection can use the documented Expo variables in a local `.env` file. Never commit a connection link or token.

## Project layout

```text
BobMobile/
├── App.tsx                    main navigation
├── src/
│   ├── api.ts                 authenticated REST client
│   ├── context/AppContext.tsx connection, synchronization, and SSE
│   ├── screens/               product screens
│   ├── components/            reusable UI and map components
│   ├── types.ts               remote contracts
│   ├── i18n.ts                fr/en/es catalogs
│   └── visualizationHtml.ts   HTML preview hardening
├── assets/                    images and icons
├── locales/                   localized native metadata
├── scripts/                   mock server and release utilities
├── app.json                   Expo configuration and permissions
└── package.json
```

`ios/`, `.expo/`, `dist/`, `build/`, `.release/`, and `node_modules/` are reproducible local outputs and are not versioned.

## Clean iOS releases

```bash
npm run ios:release:simulator  # unsigned Release binary for local validation
npm run ios:release:archive    # signed device archive for distribution
npm run ios:release:unsigned-ipa # unsigned device IPA for inspection/testing
```

The release routine removes project-local Expo and Xcode outputs, completely regenerates `ios/` with `expo prebuild --clean`, and builds into isolated DerivedData under `.release/`. Final certification validates the version and bundle identifier, rejects Dev Client, Metro, development-screen markers, source maps, and preview libraries, and confirms that required native modules such as `ExpoLocation` are linked into the binary. This prevents an outdated iOS project or CocoaPod from surviving after JavaScript dependencies change.

## Tests

Generate the iOS project before running the localization test so it can inspect the native permission strings.

```bash
npx expo prebuild --platform ios --no-install
npm run typecheck
npm run test:i18n
npm run test:markdown
npm run test:timestamps
npm run test:visualization
npm run test:maps
npm run doctor
```

Chat display rules (assistant Markdown repairs and message timestamps) live in
`@bob-work/chat-display` under `BobDesktop/packages/chat-display`. BobMobile must
not fork those helpers — Desktop remains the source of truth.

Before shipping, validate at minimum a real Mac connection, prompt submission, an approval, opening an artifact, and enabling/disabling location on a simulator or physical device.

## Security and privacy

- The connection token is stored in SecureStore.
- Integration secrets remain on BobDesktop.
- HTML previews block unauthorized navigation.
- Photo, microphone, notification, and location permissions are requested only when needed.
- Location is never enabled in the background.
- Signing out removes the local mobile session; disabling Remote Control revokes access on the Mac.

## Troubleshooting

- **Expired link:** recreate the link in BobDesktop and reconnect BobMobile.
- **History unavailable:** confirm that BobDesktop is running and that its tunnel is ready.
- **Location denied:** re-enable BobMobile permission in iOS or Android settings, then tap *Refresh*.
- **Native modules added:** rerun `npm run ios` or `npm run android`; an Expo refresh alone may be insufficient.
- **Blank preview:** check network access to authorized resources and inspect Metro/WebView logs.
