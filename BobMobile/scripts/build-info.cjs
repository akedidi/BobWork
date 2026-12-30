const fs = require('node:fs')
const path = require('node:path')
const { randomUUID } = require('node:crypto')

/** Called once when Metro loads for a build; never runs inside the phone. */
function prepareBuildInfo(root) {
  const version = JSON.parse(fs.readFileSync(path.join(root, 'app.json'), 'utf8')).expo.version
  const info = { version, buildId: `M-${randomUUID()}`, builtAt: new Date().toISOString() }
  fs.writeFileSync(path.join(root, 'src', 'buildInfo.generated.json'), `${JSON.stringify(info, null, 2)}\n`)
  return info
}
module.exports = { prepareBuildInfo }
