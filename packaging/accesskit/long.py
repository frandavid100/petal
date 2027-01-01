"""Un documento largo de prueba: long.py SALIDA.docx"""
import sys, zipfile
ns = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
text = "The quick brown fox jumps over the lazy dog while the rain falls on the plain. " * 5
body = "".join(f"<w:p><w:r><w:t>{n}. {text}</w:t></w:r></w:p>" for n in range(1, 1201))
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
    z.writestr("_rels/.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
    z.writestr("word/document.xml", f'<?xml version="1.0"?><w:document {ns}><w:body>{body}<w:sectPr/></w:body></w:document>')
