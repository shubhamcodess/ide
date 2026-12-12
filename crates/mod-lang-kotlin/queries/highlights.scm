; Kotlin highlights. Captures are core-syntax token kinds; @none clears.
; For identical ranges the earlier pattern wins.

(line_comment) @comment
(block_comment) @comment
(shebang) @comment
(escape_sequence) @escape
(string_literal) @string
(multiline_string_literal) @string
(character_literal) @string
(interpolation) @none
(interpolation ["${" "}"] @escape)

[(number_literal) (float_literal)] @number

((identifier) @constant
  (#any-of? @constant "true" "false" "null"))

(annotation "@" @annotation)
(annotation (user_type (identifier) @annotation))
(annotation (constructor_invocation (user_type (identifier) @annotation)))
(file_annotation "@" @annotation)

(package_header (qualified_identifier) @namespace)
(import (qualified_identifier) @namespace)

(function_declaration name: (identifier) @function)
(call_expression (identifier) @function)
(call_expression (navigation_expression "." (identifier) @function))
(callable_reference (identifier) @function)

(class_parameter ["val" "var"] (identifier) @property)
(class_parameter (identifier) @parameter)
(parameter (identifier) @parameter)
(lambda_parameters (variable_declaration (identifier) @parameter))

(property_declaration
  (modifiers (property_modifier "const"))
  (variable_declaration (identifier) @constant))
(property_declaration (variable_declaration (identifier) @property))
(navigation_expression "." (identifier) @property)
(enum_entry (identifier) @constant)

(class_declaration name: (identifier) @type)
(object_declaration name: (identifier) @type)
(type_alias type: (identifier) @type)
(user_type (identifier) @type)
(type_parameter (identifier) @type)
(constructor_invocation (user_type (identifier) @type))

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(label) @label
(this_expression) @keyword
(super_expression) @keyword

[
  "abstract" "actual" "annotation" "as" "by" "catch" "class" "companion"
  "const" "constructor" "crossinline" "data" "delegate" "do" "dynamic"
  "else" "enum" "expect" "external" "field" "file" "final" "finally" "for"
  "fun" "get" "if" "import" "in" "infix" "init" "inline" "inner" "interface"
  "internal" "is" "lateinit" "noinline" "object" "open" "operator" "out"
  "override" "package" "param" "private" "property" "protected" "public"
  "receiver" "return" "sealed" "set" "setparam" "super" "suspend" "tailrec"
  "this" "throw" "try" "typealias" "val" "value" "var" "vararg" "when"
  "where" "while"
] @keyword
