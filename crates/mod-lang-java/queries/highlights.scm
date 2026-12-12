; Java highlights. Captures are core-syntax token kinds; @none clears.
; For identical ranges the earlier pattern wins.

(line_comment) @comment
(block_comment) @comment
(escape_sequence) @escape
(string_literal) @string
(character_literal) @string

[
  (decimal_integer_literal)
  (hex_integer_literal)
  (octal_integer_literal)
  (binary_integer_literal)
  (decimal_floating_point_literal)
  (hex_floating_point_literal)
] @number

[(true) (false) (null_literal)] @constant

(marker_annotation "@" @annotation name: (_) @annotation)
(annotation "@" @annotation name: (_) @annotation)
(annotation_type_declaration "@interface" @keyword)

(package_declaration [(identifier) (scoped_identifier)] @namespace)
(import_declaration [(identifier) (scoped_identifier)] @namespace)

(method_declaration name: (identifier) @function)
(constructor_declaration name: (identifier) @function)
(compact_constructor_declaration name: (identifier) @function)
(method_invocation name: (identifier) @function)
(method_reference "::" (identifier) @function)
(annotation_type_element_declaration name: (identifier) @function)

(formal_parameter name: (identifier) @parameter)
(spread_parameter (variable_declarator name: (identifier) @parameter))
(catch_formal_parameter name: (identifier) @parameter)
(lambda_expression parameters: (identifier) @parameter)
(inferred_parameters (identifier) @parameter)

(field_declaration declarator: (variable_declarator name: (identifier) @property))
(constant_declaration declarator: (variable_declarator name: (identifier) @constant))
(field_access field: (identifier) @property)
(enum_constant name: (identifier) @constant)

(class_declaration name: (identifier) @type)
(interface_declaration name: (identifier) @type)
(enum_declaration name: (identifier) @type)
(record_declaration name: (identifier) @type)
(annotation_type_declaration name: (identifier) @type)
(type_identifier) @type
[(integral_type) (floating_point_type) (boolean_type) (void_type)] @type

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(labeled_statement (identifier) @label)
(this) @keyword
(super) @keyword

[
  "abstract" "assert" "break" "case" "catch" "class" "continue" "default" "do"
  "else" "enum" "exports" "extends" "final" "finally" "for" "if" "implements"
  "import" "instanceof" "interface" "module" "native" "new" "open" "opens"
  "package" "permits" "private" "protected" "provides" "public" "record"
  "requires" "return" "sealed" "static" "strictfp" "switch" "synchronized"
  "throw" "throws" "to" "transient" "transitive" "try" "uses" "volatile"
  "when" "while" "with" "yield" "non-sealed"
] @keyword
