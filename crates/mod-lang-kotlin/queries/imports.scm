; Kotlin package and imports.
(package_header (qualified_identifier) @package)
(import
  (qualified_identifier) @import.path
  "*"? @import.wildcard
  (identifier)? @import.alias) @import
