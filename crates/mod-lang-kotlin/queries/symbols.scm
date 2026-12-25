; Kotlin declarations. @definition.<kind> on the declaration, @name, @detail.
; A function inside a type is reported as a method by the engine.

(package_header (qualified_identifier) @name) @definition.package
(class_declaration "interface" name: (identifier) @name) @definition.interface
(class_declaration (modifiers (class_modifier "enum")) name: (identifier) @name) @definition.enum
(class_declaration (modifiers (class_modifier "annotation")) name: (identifier) @name) @definition.annotation
(class_declaration name: (identifier) @name (primary_constructor (class_parameters) @detail)) @definition.class
(class_declaration name: (identifier) @name) @definition.class
(object_declaration name: (identifier) @name) @definition.object
(companion_object name: (identifier) @name) @definition.object
(companion_object) @definition.object
(function_declaration name: (identifier) @name (function_value_parameters) @detail) @definition.function
(secondary_constructor (function_value_parameters) @detail) @definition.constructor
(class_parameter ["val" "var"] (identifier) @name) @definition.property
(property_declaration
  (modifiers (property_modifier "const"))
  (variable_declaration (identifier) @name)) @definition.constant
; Only of a file or a type: a `val` in a body is a variable, not a member.
(source_file
  (property_declaration (variable_declaration (identifier) @name)) @definition.property)
(class_body
  (property_declaration (variable_declaration (identifier) @name)) @definition.property)
(enum_class_body
  (property_declaration (variable_declaration (identifier) @name)) @definition.property)
(enum_entry (identifier) @name) @definition.enum_member
(type_alias type: (identifier) @name) @definition.type_alias
