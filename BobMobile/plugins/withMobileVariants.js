const { withInfoPlist, withXcodeProject } = require('expo/config-plugins')

// Two app identities share the same responsive UI and mobile/desktop services.
// xcodebuild overrides these defaults for the Duo artifact without rewriting JS.
module.exports = function withMobileVariants(config) {
  config = withInfoPlist(config, config => {
    config.modResults.CFBundleDisplayName = '$(BOB_MOBILE_DISPLAY_NAME)'
    config.modResults.BobMobileVariant = '$(BOB_MOBILE_VARIANT)'
    return config
  })
  return withXcodeProject(config, config => {
    const project = config.modResults
    const configs = project.pbxXCBuildConfigurationSection()
    for (const key of Object.keys(configs)) {
      const settings = configs[key]?.buildSettings
      if (!['com.bobwork.mobile', '$(BOB_MOBILE_APP_IDENTIFIER)'].includes(settings?.PRODUCT_BUNDLE_IDENTIFIER?.replace(/"/g, ''))) continue
      settings.PRODUCT_BUNDLE_IDENTIFIER = '"$(BOB_MOBILE_APP_IDENTIFIER)"'
      settings.BOB_MOBILE_APP_IDENTIFIER = 'com.bobwork.mobile'
      settings.BOB_MOBILE_DISPLAY_NAME = '"Bob Mobile"'
      settings.BOB_MOBILE_VARIANT = 'iphone'
    }
    return config
  })
}
