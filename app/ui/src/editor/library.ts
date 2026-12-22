/** Sources of libraries the daemon keeps for reading: they open like files, but are not to be edited. */
export const isLibrary = (root: string) => /[\\/](lsp|build)[\\/]library$/.test(root);
