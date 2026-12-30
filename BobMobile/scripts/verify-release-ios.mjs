#!/usr/bin/env node
import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(fileURLToPath(new URL('..', import.meta.url)))
const config = JSON.parse(readFileSync(join(root, 'app.json'), 'utf8')).expo
const bundle = resolve(process.argv[2] || '')
if (!process.argv[2]) throw new Error('Usage: node scripts/verify-release-ios.mjs /path/to/BobMobile.app')
const plist = join(bundle, 'Info.plist')
statSync(plist)
const unsigned = process.argv.includes('--unsigned')
const variant = process.argv.includes('--duo') ? 'duo' : 'iphone'
const expectedIdentifier = variant === 'duo' ? `${config.ios.bundleIdentifier}.duo` : config.ios.bundleIdentifier

const plistValue = key => execFileSync('/usr/libexec/PlistBuddy', ['-c', `Print :${key}`, plist], { encoding: 'utf8' }).trim()
if (unsigned && plistValue('CFBundleSupportedPlatforms:0') !== 'iPhoneOS') throw new Error('Unsigned validation is only for physical iPhone build artifacts')
if (plistValue('CFBundleIdentifier') !== expectedIdentifier) throw new Error('Unexpected iOS bundle identifier')
if (plistValue('BobMobileVariant') !== variant) throw new Error('Unexpected mobile variant')
if (plistValue('CFBundleDisplayName') !== (variant === 'duo' ? 'Bob Mobile Duo' : 'Bob Mobile')) throw new Error('Unexpected mobile app name')
if (plistValue('CFBundleShortVersionString') !== config.version) throw new Error('The iOS bundle version does not match app.json')
const bundledJavaScript = readFileSync(join(bundle, 'main.jsbundle'))
// A later build can update the generated source. Prefer the record belonging
// to this artifact, then the just-generated record for a newly built bundle.
const buildInfo = [join(dirname(bundle), 'BobMobile.build-info.json'), join(root, 'src/buildInfo.generated.json')]
  .flatMap(path => { try { return [JSON.parse(readFileSync(path, 'utf8'))] } catch { return [] } })
  .find(info => info?.version === config.version && /^M-[0-9a-f-]{36}$/.test(info.buildId ?? '') && Number.isFinite(Date.parse(info.builtAt)) && bundledJavaScript.includes(Buffer.from(info.buildId)))
if (!buildInfo) throw new Error('Missing build record or bundle/build identifier mismatch')
if (!plistValue('UIApplicationSceneManifest:UISceneConfigurations:UIWindowSceneSessionRoleApplication:0:UISceneDelegateClassName').endsWith('.BobMobileSceneDelegate')) {
  throw new Error('BobMobile scene lifecycle is missing; current iOS releases reject the legacy application startup')
}

const executableName = plistValue('CFBundleExecutable')
const executable = join(bundle, executableName)
statSync(executable)

// Expo SecureStore uses the Apple keychain. An unsigned simulator build can
// reach the desktop API but then fails with errSecMissingEntitlement (-34018)
// while saving the connection, which the UI previously reported as a network
// failure. Reject unsigned or invalid bundles before they can be installed.
// Simulator signatures can have an empty entitlement plist, but Xcode must
// embed the simulated application identifier in the native executable. Merely
// ad-hoc signing a CODE_SIGNING_ALLOWED=NO build does not restore that identity.
if (!unsigned) execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', bundle], { stdio: 'pipe' })
if (plistValue('CFBundleSupportedPlatforms:0') === 'iPhoneSimulator') {
  const identity = readFileSync(executable).toString('latin1').match(/<key>application-identifier<\/key>\s*<string>([^<]+)<\/string>/)?.[1]
  if (!identity?.endsWith(`.${expectedIdentifier}`)) {
    throw new Error('Simulator application identity is missing or incorrect; rebuild with Xcode code signing enabled for SecureStore access')
  }
}
const forbidden = []
const files = []
const walk = directory => {
  for (const name of readdirSync(directory)) {
    const path = join(directory, name)
    const stat = statSync(path)
    if (stat.isDirectory()) {
      if (/\.dSYM$/i.test(name)) forbidden.push(path)
      else walk(path)
    } else {
      files.push(path)
      if (/\.map$/i.test(name)) forbidden.push(path)
      if (/\.debug\.dylib$|__preview\.dylib$|expo-dev-(client|launcher|menu)/i.test(path)) forbidden.push(path)
    }
  }
}
walk(bundle)
for (const entry of readdirSync(bundle).filter(name => name.endsWith('.lproj'))) {
  const path = join(bundle, entry, 'InfoPlist.strings')
  try {
    const name = execFileSync('/usr/bin/plutil', ['-extract', 'CFBundleDisplayName', 'raw', '-o', '-', path], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    if (name !== (variant === 'duo' ? 'Bob Mobile Duo' : 'Bob Mobile')) throw new Error(`Localized app name overrides the variant: ${entry}`)
  } catch (error) { if (!('status' in error)) throw error }
}
if (forbidden.length) throw new Error(`Development artifacts leaked into iOS release: ${forbidden.join(', ')}`)

for (const marker of ['expo-development-client', 'localhost:8081', 'EXPO_PUBLIC_BOB_MOBILE_DEV_SCREEN', 'native-ui-test-key', 'ui-fixture-initialized', 'pending-ui-config.json']) {
  if (files.some(path => readFileSync(path).includes(Buffer.from(marker)))) {
    throw new Error(`Development marker found in iOS release: ${marker}`)
  }
}

// Expo's optimized JS bundle contains the symbol name EXDevLauncher in its
// generic exception bridge even when expo-dev-client is not linked. Treat it
// as a leak only when it appears in native executable/framework content.
const nativeFiles = files.filter(path => !path.endsWith('/main.jsbundle'))
if (nativeFiles.some(path => readFileSync(path).includes(Buffer.from('EXDevLauncher')))) {
  throw new Error('Native EXDevLauncher component found in iOS release')
}

// The location feature is part of the product contract. Its absence catches the
// exact stale-prebuild regression where JS referenced ExpoLocation but the old
// native application had never linked it.
const hasExpoLocation = files.some(path => path.includes('ExpoLocation.framework') || readFileSync(path).includes(Buffer.from('ExpoLocation')))
if (!hasExpoLocation) throw new Error('ExpoLocation is missing from the native release bundle')

for (const name of ['BobMobileNative', 'ExpoCamera', 'ExpoSpeech', 'ExpoCrypto']) {
  if (!nativeFiles.some(path => readFileSync(path).includes(Buffer.from(name)))) throw new Error(`${name} is missing from the native release bundle`)
}
for (const key of ['NSCameraUsageDescription', 'NSMicrophoneUsageDescription', 'NSSpeechRecognitionUsageDescription', 'NSLocalNetworkUsageDescription']) {
  if (!plistValue(key)) throw new Error(`Missing iOS permission description: ${key}`)
}
console.log(`iOS Release bundle verified${unsigned ? ' (unsigned; installation requires Apple signing)' : ''}: ${bundle}`)
console.log(`Version: ${config.version}; identifier: ${expectedIdentifier}`)
writeFileSync(join(dirname(bundle), 'BobMobile.build-info.json'), JSON.stringify({ ...buildInfo, applicationId: expectedIdentifier }, null, 2) + '\n')
console.log(`Build: ${buildInfo.buildId}; built at: ${buildInfo.builtAt}`)
