# Petal en la Microsoft Store

La tienda firma gratis los paquetes MSIX, así que Windows no avisa al instalarlos. Se sigue lo que hizo [Leaf](https://github.com/frandavid100/leaf/blob/main/docs/MICROSOFT_STORE.md).

## El paquete

- `packaging/microsoft-store/package.ps1` envuelve, sin recompilar, el ZIP de una ejecución de `windows-mac.yml` que ha pasado. `test.ps1` lo instala con un certificado de prueba, pasa `--check-package` dentro, abre una presentación desde Windows, la cambia, guarda una copia, hace las capturas de la ficha y lo desinstala. `microsoft-store.yml` hace las dos cosas y pasa las pruebas de Microsoft.
- Las capturas usan «Un jardín para las abejas» (`examples/`), la presentación de la [web de Posy](https://frandavid100.github.io/posy/petal-es.html), en el naranja de Petal.
- `identity.json` tiene los valores de **Product identity** de Partner Center, que son públicos y tienen que coincidir. En la tienda se llama «Petal Presentations», y su página es https://apps.microsoft.com/detail/9NGGPZPW4TZ8.
- Las versiones de la tienda son cuatro números que siempre suben: beta.1-windows.1 es 1.0.10011.0; rc.1, 1.0.20011.0; 0.1.0, 1.0.30001.0, y 0.1.1, 1.0.30011.0. Los da `packaging/versions.py`. Falta la regla de la 0.2.
- Preferencias y copias de recuperación van a la carpeta del paquete (`%LOCALAPPDATA%\Packages\…\LocalCache`), y Windows las borra al desinstalar. Las presentaciones no se tocan.

## Las actualizaciones

Después de publicar la versión para Windows, se lanza `microsoft-store.yml` en `main` con su ejecución en `run` y con `send`. Si pasa todas las pruebas, `send.py` envía el paquete y la tienda lo publica cuando Microsoft lo aprueba. Sin `run`, solo comprueba el acceso.

- Antes hay que escribir en `packaging/microsoft-store/news.json` las novedades desde la versión que tiene la tienda. El resto de la ficha se queda como está: las capturas y los textos se cambian en Partner Center.
- Se para si ya hay una actualización en marcha. Una enviada así no se edita en Partner Center: se borra allí y se envía otra vez.
- Los secretos `AZURE_AD_TENANT_ID`, `AZURE_AD_APPLICATION_CLIENT_ID` y `AZURE_AD_APPLICATION_SECRET` son los de la aplicación de Partner Center que ya usa Leaf, «GitHub Leaf Store», con el papel de Manager (Windows): vale para todas las apps de la cuenta. La clave caduca y solo se ve al crearla.

## El primer envío, paso a paso

Lo hace David en [Partner Center](https://aka.ms/submitwindowsapp): «Petal Presentations» y empezar un envío. Las pantallas van en este orden; lo que no sale aquí se deja como está.

1. **Pricing and availability**: todos los mercados y precio gratis.
2. **Properties**
   - **Category**: Productividad.
   - **Privacy policy URL**: https://github.com/frandavid100/petal/blob/main/docs/PRIVACY.md (obligatoria aunque no recoja nada).
   - **Website**: https://frandavid100.github.io/posy/petal.html
   - **Support contact info**: https://github.com/frandavid100/petal/issues
3. **Age ratings**: es una aplicación de productividad. No tiene violencia, sexo, drogas, apuestas ni compras, los usuarios no hablan entre sí y no comparte la ubicación ni datos personales.
4. **Packages**: el archivo `.msix`. La tienda lo firma. Solo para escritorio de Windows 10 y 11.
5. **Store listings**: en español y en inglés, con los textos de abajo y las cuatro capturas de cada idioma, en orden. Como **Store logo** de 300 × 300, `icono-300.png`.
   - **Additional license terms**: https://github.com/frandavid100/petal/blob/main/LICENSE, para que valga la GPL-3.0-or-later en lugar de la licencia de Microsoft.
   - **Copyright and trademark info**: David Prieto. GPL-3.0-or-later.
6. **Submission options**
   - **Restricted capabilities**, motivo de `runFullTrust`: "Petal is a desktop presentation editor built with GTK. It is a Win32 program and needs full trust to run and to open and save the presentations the user chooses."
   - **Notes for certification**: "Petal needs no account and no Internet connection. To try it, start it, write on the first slide, save with Ctrl+S and present with F5. It is a beta, as the description says."

Normas que afectan a la ficha:

- El programa tiene que funcionar por completo (10.1.2) y la ficha, contar sus límites (10.1.1). La tienda no tiene etiqueta de versión de prueba: mientras sea beta, lo dice la descripción.
- El nombre tiene que ser único y no puede llevar texto publicitario ni palabras clave de más (10.1.1). Los términos de búsqueda son siete como mucho y sin nombres de productos ajenos (10.1.3): «PowerPoint» solo va en la descripción.

## Ficha en español

**Descripción breve**: Crea, edita y presenta diapositivas. Petal abre y guarda archivos de PowerPoint con una interfaz sencilla.

**Descripción**:

Petal Presentations es un programa sencillo para hacer presentaciones. Abre y guarda archivos de PowerPoint (.pptx), también los que tienen contraseña.

Escribe directamente en la diapositiva y añade imágenes, formas, tablas y gráficos desde una sola barra. Empieza con los diseños de la presentación o con tus propias plantillas. Cuando presentes, tendrás tus notas y la diapositiva siguiente en tu pantalla, y el público verá solo la diapositiva.

Petal está en fase beta. No conserva todo lo que puede guardar PowerPoint, como las macros. Antes de guardar sobre un archivo, te dice si perdería algo y te ofrece guardar una copia. En Windows solo ha pasado pruebas automáticas: trabaja con copias de tus presentaciones y cuéntanos los fallos.

Es gratis, sin anuncios ni cuentas, y no recoge datos. Es software libre: su código está en github.com/frandavid100/petal. Utiliza el motor DeckCraft, y su interfaz, sus pruebas y su empaquetado se escriben con asistencia de IA.

Petal es un proyecto independiente, sin relación con Microsoft. PowerPoint es una marca de Microsoft.

**Características**:

- Texto, imágenes, formas, tablas y gráficos
- Transiciones y animaciones
- Vista del orador, con tus notas en otra pantalla
- Vídeos y sonidos al presentar
- Comentarios, ortografía y revisión de accesibilidad
- Comparación de dos versiones de una presentación
- Exportación a PDF
- Presentaciones con contraseña
- Recuperación del trabajo sin guardar
- En español y en inglés, con tema claro y oscuro

**Términos de búsqueda**: presentaciones, diapositivas, pptx, editor de presentaciones, software libre

**Pies de las capturas**:

1. Escribe directamente en la diapositiva
2. Crea gráficos y edita los que ya trae un archivo
3. Escribe en las tablas, con tema claro u oscuro
4. Coloca las imágenes donde quieras

## Ficha en inglés

**Descripción breve**: Create, edit and present slides. Petal opens and saves PowerPoint files with a simple interface.

**Descripción**:

Petal Presentations is a simple program for making presentations. It opens and saves PowerPoint files (.pptx), including those with a password.

Write directly on the slide, and add pictures, shapes, tables and charts from a single bar. Start from the presentation's layouts or from your own templates. When you present, you have your notes and the next slide on your screen, and the audience sees only the slide.

Petal is in beta. It does not keep everything PowerPoint can store, such as macros. Before saving over a file, it tells you if anything would be lost and offers to save a copy. On Windows it has only passed automatic checks: work on copies of your presentations and tell us about any problem.

It is free, with no ads or accounts, and it collects no data. It is free software: its code is at github.com/frandavid100/petal. It uses the DeckCraft engine, and its interface, tests and packaging are written with AI assistance.

Petal is an independent project, not related to Microsoft. PowerPoint is a trademark of Microsoft.

**Características**:

- Text, pictures, shapes, tables and charts
- Transitions and animations
- Presenter view, with your notes on another screen
- Videos and sounds while presenting
- Comments, spelling and accessibility checks
- Comparison of two versions of a presentation
- PDF export
- Presentations with a password
- Recovery of unsaved work
- In English and Spanish, in light or dark style

**Términos de búsqueda**: presentations, slides, pptx, presentation editor, free software

**Pies de las capturas**:

1. Write directly on the slide
2. Create charts and edit the ones a file already has
3. Write in tables, in light or dark style
4. Place pictures wherever you want
