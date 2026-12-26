# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [0.2.1] - 2026-12-26

### Cambiado

- La **calidad gráfica** ligera también calcula con menos resolución las imágenes del
  plano: coloreado de dominio, fractales, cuencas y mapas de las EDP. Lo que se
  exporta sale siempre a resolución completa.
- Icono nuevo.

### Corregido

- Al desplazarse o ampliar una imagen del plano costosa, la parte de abajo se veía a
  bloques. Ahora se ve la última imagen completa y la nueva aparece de una vez.
- Un fractal, un coloreado o unas cuencas ya no desaparecen al ampliar mucho: la
  última imagen sigue a la vista hasta que la CPU termina la nueva. Si no hay ninguna
  anterior, el visor avisa de que está calculando.

## [0.2.0] - 2026-12-24

### Añadido

- **Espacio abierto**, sin caja: nada se corta por algo que no se haya pedido.
  Esferas, toros, sólidos, curvas y trayectorias se dibujan siempre enteros, y lo
  infinito sigue a la vista y se desvanece a lo lejos.
- Suelo infinito con rejilla adaptativa, ejes que atraviesan la vista e indicador
  de orientación.
- Zoom hacia el cursor sin límites prácticos y desplazamiento libre.
- Dominio propio de cada objeto en la pestaña **Estilo**: `x`, `y`, `z` y sus
  parámetros.
- `Mayús+F` encuadra la selección. Si algo queda fuera de la vista se ofrece
  encuadrar, sin mover la cámara.
- Caja opcional con **Ajustar la caja al contenido** y aviso de lo que recorta.
- Las imágenes se pueden ajustar al contenido, y las mallas de superficies
  infinitas piden la región, visible en el visor.
- **Geometría interactiva**, con su pestaña y 33 herramientas: puntos, rectas,
  circunferencias, polígonos, planos, cuerpos, intersecciones, medidas y lugares
  geométricos, con el ratón o por escrito (`segment(A, B)`, `circle(C, r)`…).
- **Puntos que se arrastran** en 2D y 3D, ligados a parámetros o sujetos a un
  objeto, con imán a la rejilla y a las figuras. Los objetos pueden dejar rastro.
- **Primitivas** por reglas (sustitución, partes, fracciones simples,
  trigonométricas). Solo se muestran si al derivarlas se recupera el integrando; si
  no se encuentra ninguna, se dice y queda el valor numérico.
- **Límites**, laterales y en el infinito; **sumatorios y productorios** con su
  criterio de convergencia; series de **Taylor** y **Fourier** con slider de términos.
- **Ecuaciones y sistemas no lineales**: `solve(cos(x) = x/3, x)` da el resultado
  exacto cuando se puede y, si no, todas las soluciones de una región. `polyroots`
  da también las raíces complejas.
- `expand`, `factor`, `apart` y derivación implícita.
- **Varias variables**: puntos críticos clasificados con la hessiana,
  multiplicadores de Lagrange y recorrido del descenso por gradiente.
- **Cálculo vectorial**: divergencia, rotacional, laplaciano, integrales de línea y
  de superficie, flujo, longitud de arco, área, curvatura, torsión y triedro de
  Frenet, que se anima con un parámetro.
- Sumas de **Riemann** y método de **Newton** paso a paso, dibujados.
- **Mostrar pasos** en derivadas, primitivas y reducción de matrices.
- **Álgebra exacta** con matrices racionales de cualquier tamaño: forma
  escalonada, determinante, inversa, rango, núcleo, imagen, Gram-Schmidt,
  diagonalización, cambio de base, exponencial y componentes principales, con su
  dibujo.
- Las matrices también se pueden escribir con punto y coma: `[1, 2; 3, 4]`.
- **Datos**, con su pestaña: tablas editables en la lista que se pegan desde una hoja
  de cálculo o se importan de CSV, TSV y JSON, columnas calculadas, nubes de puntos
  en 2D y 3D, medidas estadísticas e histogramas.
- **Ajuste de modelos** lineales y no lineales, `y_1 ~ m x_1 + b`, con errores
  estándar, R², residuos y aviso si no converge.
- Interpolación lineal y con splines, y distribuciones normal, binomial, Poisson, t y
  χ² con probabilidades sombreadas.
- MCP: `import_data` y `fit_model`.
- MCP: `solve`, `integrate_symbolic`, `limit`, `series` y `batch`, que ejecuta
  varias herramientas en un solo paso de deshacer; `steps` en las de cálculo, y más
  operaciones en `differentiate` y `linear_algebra`.
- **Listas**: rangos `[1...10]`, comprensiones `[n^2 for n = 1...6]`, elementos
  `L[3]` y operaciones elemento a elemento. Una lista dentro de una fórmula dibuja una
  **familia** completa: `y = sin(k x) for k = 1...4`.
- **Números complejos** en las filas `complex:`, con el resultado exacto, y
  **coloreado de dominio** en la GPU: `complex: w = (z^2-1)/(z^2+1)`.
- **Sucesiones recursivas**, `a_{n+1} = 0.5 a_n + 1`, con su serie, su telaraña y su
  diagrama de bifurcación.
- **Grados o radianes** en cada proyecto, siempre a la vista en el visor.
- **Reloj `t`**: las fórmulas que lo usan avanzan solas, con reproducir, pausar,
  rebobinar y velocidad.
- Muestras aleatorias `random(n)` y `randn(n)`, reproducibles con semilla.
- **LaTeX**: se pega en el editor o en la lista y se copian filas y resultados.
- MCP: `set_clock`, `set_angle_unit`, `resample` y `to_latex`; `add_expression` y
  `update_expression` admiten LaTeX.
- MCP: `construct` y `move_point`; `trail` en el estilo.
- Integrador implícito **Radau IIA** de orden 5, adaptativo y con jacobiana
  simbólica, para sistemas rígidos. El modo **Automático** pasa a él cuando hace
  falta y lo indica.
- **Sucesos**: cruces por cero de funciones de los estados, que se marcan y pueden
  detener la solución.
- **Secciones de Poincaré** en 2D y 3D.
- **Exponentes de Lyapunov** con su error estándar, y **cuencas de atracción** con los
  atractores que las forman.
- **Fractales** de Mandelbrot, Julia y Newton de cualquier fórmula, en la GPU y con
  zoom: `complex: mandelbrot(z^2 + c)`.
- **Ecuaciones en derivadas parciales** en 1D y 2D, `pde: u_t = 0.1 u_xx`, con sus
  condiciones en filas aparte: calor, ondas, advección, reacción y difusión, Laplace y
  Poisson. Se animan como perfil, mapa de color o superficie y muestran su estabilidad y
  su error estimado; un problema mal planteado se rechaza con su motivo.
- **Color por expresión**: cada superficie se puede colorear por altura, pendiente,
  curvatura o cualquier fórmula, con su escala a la vista.
- **Transparencia correcta** entre superficies que se cruzan, sin depender del orden, y
  sombras de contacto opcionales.
- **Curvas de intersección** entre superficies y con planos: `intersect(f, g)`.
- **Sección interactiva**: un plano que se arrastra en 3D y su corte en la vista 2D.
- **Textos anclados** a puntos y curvas, con fórmulas maquetadas y valores.
- Las superficies se dibujan con más detalle donde más se curvan.
- **Animaciones** en GIF, APNG o secuencia de PNG: giro de la cámara, barrido de un
  parámetro o una simulación, con su duración, fotogramas por segundo y tamaño.
- Imágenes PNG de hasta 8192 píxeles por lado y **SVG** vectorial de la vista 2D.
- Mallas **3MF** y **GLB** con color, además de STL y OBJ, de un objeto o de todos los
  visibles.
- **Informe** del proyecto en una sola página HTML, sin scripts.
- Las exportaciones largas avanzan en segundo plano y se pueden cancelar.
- Mapas de color Viridis, Cividis, Magma, gris y uno para cantidades con signo.
- MCP: `set_section`, `export_image`, `export_animation` y `export_report`; `.3mf`, `.glb`
  y `all_visible` en `export_mesh`.
- MCP: `lyapunov`, `basins` y `solve_pde`.
- Sistemas preparados: Duffing, Robertson, Van der Pol rígido, doble pozo, calor, cuerda
  vibrante, Burgers, membrana, Laplace y Gray-Scott.
- MCP: `poincare_section`; `events` y los métodos `radau` y `auto` en
  `simulate_ode`.
- MCP: `set_space_mode` y `fit_view`; `target` en `set_camera`, `fit` en
  `capture_view`, `region` en `export_mesh` y `domain` en el estilo.

- **Pantalla de inicio** con los proyectos recientes y una galería de 42 ejemplos con
  miniaturas. Se puede desactivar.
- **Varios proyectos en pestañas**, cada uno con su historial y su copia de
  recuperación.
- **Vistas guardadas** y **modo presentación** a pantalla completa, que las recorre sin
  modificar el proyecto.
- Los proyectos y los datos se abren soltándolos en la ventana, y el visor admite gestos
  táctiles.
- Preferencias de cifras mostradas, fracciones o decimales, calidad gráfica, colores
  distinguibles con daltonismo y alto contraste.
- MCP: `new_project`, `list_projects`, `switch_project`, `close_project`, `save_view`,
  `show_view`, `remove_view` y `present`. En total son 59 herramientas; las de la versión
  anterior conservan su nombre y sus parámetros.

### Cambiado

- Abrir, crear o cargar un ejemplo usa una pestaña nueva si el proyecto actual tiene
  contenido.
- Los arcos de valores notables son exactos: `acos(√2/2)` es `π/4`.
- Un parámetro `t` nuevo es un reloj que no se detiene. Los proyectos anteriores
  conservan su animación.
- Las palabras nuevas del lenguaje, como `area`, `line`, `sum`, `mean`, `for` o
  `random`, quedan reservadas. Los proyectos anteriores que las usaban como nombres se convierten al abrirlos.
- El método de integración predeterminado es el automático. En los sistemas que no
  son rígidos da los mismos resultados que Dormand-Prince.
- Los proyectos usan `schema_version: 2`. Los de la versión 1 se convierten al
  abrirlos: con los límites de fábrica pasan a espacio abierto y con límites
  propios conservan su caja.

### Corregido

- Copiar y pegar usan el portapapeles del sistema. En la 0.1.0 solo funcionaban dentro de
  la propia ventana.
- Muchos cálculos simultáneos ya no pueden agotar la pila y cerrar el programa.
- Con zoom profundo, las superficies se calculan en doble precisión en la CPU y se
  avisa.
- Las implícitas que tocan el cero sin cambiar de signo, como
  `(x^2 + y^2 + z^2 - 1)^2 = 0`, `abs(x - y) = 0` o `cos(x) = 1`, se dibujan.
- El encuadre de los péndulos y de los diagramas de telaraña ya no salta con la
  animación ni corta el movimiento.
- Los autovalores conjugados se escriben como `a ± bi`, sin `1i` ni signos dobles.
- La tabla de una superficie sigue el orden de la rejilla.
- Los controles del visor ya no tapan el nombre del eje ni la leyenda, que busca
  la esquina con menos curvas.
- Las raíces en las que la función toca el cero con pendiente nula indican su error
  real.
- Las etiquetas del inspector no se recortan y las fórmulas largas indican que
  continúan.

## [0.1.0] - 2026-12-23

### Añadido

- Editor de fórmulas maquetadas que se editan en el sitio, con autocompletado y
  modo texto.
- Gráficas 2D: curvas explícitas, polares, paramétricas e implícitas,
  inecuaciones, funciones a trozos, campos y puntos notables.
- Gráficas 3D aceleradas por GPU: superficies explícitas, paramétricas e
  implícitas, coordenadas cilíndricas y esféricas, curvas de nivel, planos de
  corte, campos vectoriales con flechas, líneas de corriente y flujo animado.
- Parámetros con sliders y animación que no recompilan la escena.
- Cálculo simbólico: derivadas, gradiente, Jacobiana, tangentes, planos
  tangentes y series de Taylor.
- Cálculo numérico: integrales simples, dobles y triples con error estimado,
  raíces, extremos, intersecciones y sólidos de revolución.
- Álgebra lineal: sistemas, autovalores, LU, QR, SVD y visualización de
  transformaciones en 2D y 3D.
- Sistemas dinámicos: RK4 y Dormand-Prince 5(4), retratos de fase, equilibrios
  clasificados, series temporales, barridos y diagramas de bifurcación.
- Proyectos `.mathaxis` con deshacer, autoguardado y recuperación, y trece
  ejemplos incluidos.
- Exportación a STL, OBJ, PNG, CSV y JSON.
- Servidor MCP local por Streamable HTTP con 28 herramientas y puente stdio.
- Interfaz en español e inglés con temas oscuro y claro.
- Instalador para Windows y versión portable.

[0.2.1]: https://github.com/miguelserrac/MathAxis/releases/tag/v0.2.1
[0.2.0]: https://github.com/miguelserrac/MathAxis/releases/tag/v0.2.0
[0.1.0]: https://github.com/miguelserrac/MathAxis/releases/tag/v0.1.0
