"use strict";
const { platform, arch, report } = process;
let target;
if (platform === 'darwin' && ['x64', 'arm64'].includes(arch)) target = `darwin-${arch}`;
if (platform === 'win32' && arch === 'x64') target = 'win32-x64-msvc';
if (platform === 'linux' && ['x64', 'arm64'].includes(arch)) {
  const glibc = report?.getReport()?.header?.glibcVersionRuntime;
  if (!glibc) throw new Error(`bluepencil: unsupported Linux libc for ${arch}; glibc is required`);
  target = `linux-${arch}-gnu`;
}
if (!target) throw new Error(`bluepencil: unsupported platform ${platform}/${arch}`);
try { module.exports = require(`./bluepencil.${target}.node`); }
catch (cause) { throw new Error(`bluepencil: bundled native addon for ${target} could not load`, { cause }); }
module.exports.AnalysisSession = require('./session.cjs').AnalysisSession;
