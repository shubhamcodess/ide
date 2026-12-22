; Tags
(STag (Name) @keyword)
(ETag (Name) @keyword)
(EmptyElemTag (Name) @keyword)
; A closing tag that fits nothing.
(ERROR (Name) @keyword)
(Attribute (Name) @annotation)
(Attribute (AttValue) @string)
[ "<" ">" "</" "/>" ] @namespace

; Declaration and processing instructions
[ "<?" "?>" ] @namespace
"xml" @keyword
[ "version" "encoding" "standalone" ] @annotation
[ (EncName) (VersionNum) "yes" "no" ] @string
(PI) @namespace
(PI (PITarget) @keyword)
(StyleSheetPI "xml-stylesheet" @keyword)
(XmlModelPI "xml-model" @keyword)
(PseudoAtt (Name) @annotation)
(PseudoAtt (PseudoAttValue) @string)

; Doctype
(doctypedecl "DOCTYPE" @keyword)
(doctypedecl (Name) @type)
[ "PUBLIC" "SYSTEM" ] @keyword
[ (PubidLiteral) (SystemLiteral) ] @string

; Text
[ (EntityRef) (CharRef) ] @escape
(CDSect (CDStart) @keyword)
(CDSect "]]>" @keyword)
(Comment) @comment
