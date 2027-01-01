import sys
from pptx import Presentation
from pptx.util import Inches
d = Presentation()
s = d.slides.add_slide(d.slide_layouts[5])
s.shapes.title.text = "Prueba"
s.shapes.add_textbox(Inches(0.6), Inches(3.4), Inches(9), Inches(1)).text_frame.text = "Una frase corriente"
d.save(sys.argv[1])
