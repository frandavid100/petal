from pptx import Presentation
from pptx.util import Inches as I, Pt
p=Presentation(); s=p.slides.add_slide(p.slide_layouts[5]); s.shapes.title.text='Prueba de FlatPark'
for i,(f,t) in enumerate((('Calibri','Calibri: los hárboles dan sombra'),('Cambria','Cambria: una frase corriente'),('Arial','Arial: una frase corriente'),('Inter','Inter: una frase corriente'))):
    r=s.shapes.add_textbox(I(.6),I(1.8+i),I(9),I(.8)).text_frame.paragraphs[0].add_run(); r.text=t; r.font.size=Pt(30); r.font.name=f; r._r.get_or_add_rPr().set('lang','es-ES')
p.save('sin.pptx')
s=p.slides.add_slide(p.slide_layouts[5]); s.shapes.title.text='Vídeo'
s.shapes.add_movie('v.mp4',I(2),I(2),I(6),I(3.4),mime_type='video/mp4')
p.save('prueba.pptx')
from msoffcrypto.format.ooxml import OOXMLFile
OOXMLFile(open('prueba.pptx','rb')).encrypt('secreto', open('protegida.pptx','wb'))
