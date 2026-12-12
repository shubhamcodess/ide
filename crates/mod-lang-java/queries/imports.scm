; Java package and imports.
(package_declaration [(identifier) (scoped_identifier)] @package)
(import_declaration
  "static"? @import.static
  [(identifier) (scoped_identifier)] @import.path
  (asterisk)? @import.wildcard) @import
