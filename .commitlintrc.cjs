module.exports = {
  extends: ['@commitlint/config-conventional'],
  rules: {
    'type-enum': [
      2,
      'always',
      ['feat', 'fix', 'docs', 'style', 'refactor', 'perf', 'test', 'chore', 'build', 'ci', 'revert']
    ],
    'scope-enum': [
      1,
      'always',
      ['repo', 'docs', 'vault', 'editor', 'db', 'memory', 'companion', 'council', 'screen', 'ai', 'ui', 'ipc', 'tauri', 'ci', 'deps']
    ],
    'subject-empty': [2, 'never'],
    'subject-max-length': [2, 'always', 100],
    'header-max-length': [2, 'always', 120]
  }
};
