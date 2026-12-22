; An element is told by the first of these it holds: a dependency by its artifactId.
(element
  (STag (Name) @name)
  (content
    (element
      (STag (Name) @_key)
      (content (CharData) @detail)))
  (#eq? @_key "artifactId")) @definition.element

(element
  (STag (Name) @name)
  (content
    (element
      (STag (Name) @_key)
      (content (CharData) @detail)))
  (#any-of? @_key "id" "name")) @definition.element

(element
  (STag (Name) @name)
  .
  (content . (CharData) @detail .)) @definition.element

(element (STag (Name) @name)) @definition.element
(element (EmptyElemTag (Name) @name)) @definition.element
