# PDF COLOR y PDF B/N — edición personalizada

Base verificada: commit 13995ac40811dafc51dacd0e2084e27d60e7de56 de la versión 0.23.2 personalizada. La numeración interna se mantiene; el paquete se distingue por el nombre Color-BN.

## Uso

- Abrir un PDF guardado en disco y pulsar PDF COLOR o PDF B/N en la barra superior. Se imprime el estado actual del documento en un nuevo PDF, con una hoja por página visible, tamaño físico de su CropBox y orientación intrínseca originales, a escala 100 %. No se usa un controlador de impresora, ni se abre el diálogo de impresión.
- El resultado queda junto al PDF original, con sufijo _COLOR o _BN, y se abre en una pestaña. Si existe ese nombre se añade _2, _3, etc. La creación del archivo es exclusiva.
- La copia impresa no es una copia estructural del documento: incluye el contenido y los comentarios imprimibles; no conserva campos interactivos, firmas criptográficas, marcadores ni adjuntos. Los documentos firmados requieren confirmación previa. Se respetan los permisos de impresión de alta resolución.
- En B/N se utiliza la conversión vectorial nativa cuando se puede verificar el resultado; si hay contenido complejo que no puede verificarse, se emplea la rasterización en gris por teselas, con un aviso. En ese caso puede perderse la búsqueda de texto; el límite del renderizador puede reducir la resolución de planos grandes, aunque no su tamaño físico. Un error de renderizado provoca rechazo en lugar de guardar una copia parcialmente convertida.

## Prueba e instalación portátil

1. Descargar el ZIP de GitHub Actions únicamente cuando las pruebas y la compilación hayan finalizado satisfactoriamente.
2. Extraerlo en una carpeta temporal distinta y probar pdfcraft.exe junto con portable.txt. Para comprobar plantillas y firma manuscrita, usar una copia independiente de PdfCraftData, nunca el original activo.
3. Verificar documentos con tamaños mixtos (incluidos planos), orientación, escala, texto, colores, firmas digitales, plantillas y firma manuscrita. Validar una firma de prueba con un visor independiente. No utilizar documentos originales de obra para la primera prueba.
4. Cerrar todos los procesos PdfCraft. Hacer copia de seguridad de la carpeta de instalación completa. Sustituir solo los binarios y demás archivos del paquete, manteniendo el nombre y la ruta de pdfcraft.exe y el directorio PdfCraftData intacto. No borrar ni sustituir portable.txt por una configuración no portátil. Mantener el respaldo hasta validar la actualización.
5. Si falla alguna prueba, restaurar la copia anterior. El paquete no está firmado por el fabricante original.
