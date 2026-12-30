import { spawnSync } from 'node:child_process'
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join, relative, resolve } from 'node:path'

const appRoot = resolve(import.meta.dirname, '..')
const destination = join(appRoot, 'dist')
const temporary = mkdtempSync(join(tmpdir(), 'bob-work-frontend-'))

function run(command, args) {
  const result = spawnSync(command, args, {
    cwd: appRoot,
    env: process.env,
    stdio: 'inherit',
  })
  if (result.status !== 0) {
    process.exitCode = result.status ?? 1
    throw new Error(`${command} ${args.join(' ')} failed`)
  }
}

function filesUnder(root) {
  if (!existsSync(root)) return []
  const files = []
  const pending = [root]
  while (pending.length > 0) {
    const directory = pending.pop()
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name)
      if (entry.isDirectory()) pending.push(path)
      else if (entry.isFile()) files.push(path)
    }
  }
  return files
}

function sameBytes(left, right) {
  if (!existsSync(right) || statSync(left).size !== statSync(right).size) return false
  return readFileSync(left).equals(readFileSync(right))
}

function syncChangedFiles(source, target) {
  const sourceFiles = filesUnder(source)
  const expected = new Set(sourceFiles.map((path) => relative(source, path)))
  let changed = 0

  for (const current of filesUnder(target)) {
    const relativePath = relative(target, current)
    if (!expected.has(relativePath)) {
      rmSync(current)
      changed += 1
    }
  }
  for (const sourceFile of sourceFiles) {
    const relativePath = relative(source, sourceFile)
    const targetFile = join(target, relativePath)
    if (sameBytes(sourceFile, targetFile)) continue
    mkdirSync(resolve(targetFile, '..'), { recursive: true })
    copyFileSync(sourceFile, targetFile)
    changed += 1
  }
  return changed
}

try {
  run('pnpm', ['build:embedded-plugins'])
  run('pnpm', ['build:pdf-runtime'])
  run('pnpm', ['build:three-embed'])
  run('pnpm', ['exec', 'tsc'])
  run('pnpm', ['exec', 'vite', 'build', '--outDir', temporary, '--emptyOutDir'])
  const changed = syncChangedFiles(temporary, destination)
  console.log(
    changed === 0
      ? `Frontend output unchanged; preserved ${basename(destination)} timestamps.`
      : `Updated ${changed} frontend output file(s) in ${destination}.`,
  )
} finally {
  rmSync(temporary, { recursive: true, force: true })
}
