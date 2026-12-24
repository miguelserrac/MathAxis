<p align="center">
  <img src="assets/icon.png" width="96" alt="Icono de MathAxis">
</p>

<h1 align="center">MathAxis</h1>

<p align="center">
  Calculadora gráfica 2D y 3D de escritorio, con cálculo simbólico, álgebra lineal y sistemas dinámicos.
</p>

<p align="center">
  <a href="https://github.com/miguelserrac/MathAxis/actions/workflows/ci.yml"><img src="https://github.com/miguelserrac/MathAxis/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/miguelserrac/MathAxis/releases/latest"><img src="https://img.shields.io/github/v/release/miguelserrac/MathAxis?color=B04F08&label=versi%C3%B3n" alt="Última versión"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licencia-MIT-B04F08" alt="Licencia MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-B04F08" alt="Windows 10 y 11 x64">
  <img src="https://img.shields.io/badge/Rust-100%25-B04F08" alt="100 % Rust">
</p>

![Atractor de Lorenz en MathAxis](docs/mathaxis-dark.png)

Escribe una ecuación y se dibuja al momento: curvas, superficies, campos,
matrices o sistemas de ecuaciones diferenciales. Las fórmulas se ven maquetadas y
se editan en el sitio, cada letra libre se convierte en un slider y el panel de
análisis muestra derivadas, integrales, autovalores o equilibrios. Es una
aplicación nativa: funciona sin conexión, no incluye navegador embebido ni
telemetría y los datos no salen del equipo.

*MathAxis is a native 2D and 3D graphing calculator for Windows with symbolic
calculus, linear algebra and dynamical systems. The whole interface is available
in English: choose **Ver → Cambiar a inglés** to switch.*

## Instalación

Descarga la última versión desde
[Releases](https://github.com/miguelserrac/MathAxis/releases/latest):

| Archivo | Uso |
| --- | --- |
| [`MathAxis-Setup.exe`](https://github.com/miguelserrac/MathAxis/releases/latest/download/MathAxis-Setup.exe) | Instalador con acceso directo, asociación de `.mathaxis` y desinstalador |
| [`MathAxis-windows-x64-portable.zip`](https://github.com/miguelserrac/MathAxis/releases/latest/download/MathAxis-windows-x64-portable.zip) | Versión portable |
| `SHA256SUMS.txt` | Sumas de comprobación |

Requisitos: Windows 10 u 11 de 64 bits y una GPU con DirectX 12 o Vulkan.
Los binarios no están firmados digitalmente, por lo que SmartScreen puede pedir
confirmación la primera vez que se ejecutan.

## Primeros pasos

1. Escribe `z = a sin(x) cos(y)` en la primera fila y pulsa `Intro`.
2. Mueve el slider de `a`, o pulsa su botón de reproducir.
3. Con la fila seleccionada, abre **Cálculo** y pulsa **Plano tangente**.
4. Arrastra el visor para girar la escena y usa la rueda para acercarte.

La pantalla de inicio reúne los proyectos recientes y una galería con 42 ejemplos,
desde un toro paramétrico hasta la ecuación del calor. Se vuelve a ella desde
**Archivo → Pantalla de inicio**.

![Galería de ejemplos de la pantalla de inicio](docs/mathaxis-home.png)

## Qué se puede escribir

Los decimales llevan punto y la coma separa argumentos. La multiplicación puede
omitirse: `2x`, `x y`, `(x+1)(x-1)`. Los nombres griegos se convierten solos:
`theta` pasa a `θ`.

| Objeto | Ejemplo |
| --- | --- |
| Parámetro | `a = 1.5` |
| Función | `f(x) = x^2 - 1` |
| Curva | `y = sin(x)/x`, `x = y^2`, `r = 1 + cos(θ)` |
| Superficie | `z = a sin(x) cos(y)`, `z = r cos(3θ)`, `ρ = 2 + cos(4θ) sin(φ)` |
| Implícita | `x^2 + y^2 = 4`, `x^2 + y^2 + z^2/4 = 9` |
| Inecuación | `y > x^2` |
| Restricción y trozos | `z = x^2 {x^2+y^2 < 4}`, `y = {x < 0: -x, x}` |
| Paramétrica | `(cos(t), sin(t), t/5), t = 0..6pi` |
| Punto, vector y plano | `P = (1,2,3)`, `v = vector(P, (1,0,1))`, `plane(P, (0,0,1))` |
| Figuras | `segment(A, B)`, `c = circle(A, 2)`, `polygon(A, B, C)`, `sphere(A, 1)` |
| Campo vectorial | `F(x,y,z) = (-y, x, 0.2)` |
| Matriz | `A = [[2,1],[1,3]]` |
| Ecuaciones diferenciales | `x' = y`, `y' = -x`, `x(0) = 1` |
| Segundo orden | `θ'' = -(g/L) sin(θ) - k θ'` |
| Lista | `[1...10]`, `[n^2 for n = 1...6]`, `L[3]`, `randn(50)` |
| Familia | `y = sin(k x) for k = 1...4`, `x^2 + y^2 = [1, 4, 9]` |
| Número complejo | `complex: (1 + 2i)/(3 - i)` |
| Función compleja | `complex: w = (z^2-1)/(z^2+1)` |
| Sucesión | `a_{n+1} = 0.5 a_n + 1`, `a_0 = 1` |
| Mapa discreto | `map: x -> r x (1 - x)` |
| Fractal | `complex: mandelbrot(z^2 + c)`, `complex: julia(z^2 - 0.8 + 0.156i)`, `complex: newton(z^3 - 1)` |
| Ecuación en derivadas parciales | `pde: u_t = 0.1 u_xx, x = 0..1, t = 0..2` |
| Sus condiciones | `u(x, 0) = sin(pi x)`, `u(0, t) = 0`, `u_x(1, t) = 0`, `u(0, t) = u(1, t)` |
| Ajuste a unos datos | `y_1 ~ m x_1 + b`, `y_1 ~ a e^(-b x_1) + c` |
| Columnas de una tabla | `(x_1, ln(y_1))`, `mean(y_1)`, `y = x_1 x^2` |

También se puede pegar LaTeX, en el editor o en la lista, y copiar así cualquier fila
o resultado.

Las coordenadas cilíndricas son `(r, θ, z)` y las esféricas `(ρ, θ, φ)`, con θ
acimutal y φ medido desde el eje +z.

**Órdenes de cálculo:** `diff`, `grad`, `jacobian`, `tangent`, `tangentplane`,
`taylor`, `integral`, `integral2`, `integral3`, `roots`, `extrema`, `intersect`,
`revolve`, `contour`, `limit`, `sum`, `product`, `fourier`, `riemann`, `newton`,
`solve`, `polyroots`, `expand`, `factor`, `apart`, `implicitdiff`, `critical`,
`hessian`, `lagrange`, `descent`, `div`, `curl`, `laplacian`, `lineintegral`,
`surfaceintegral`, `flux`, `length`, `area`, `curvature`, `torsion` y `frenet`.
**De álgebra:** `transpose`, `det`, `inv`, `rank`, `trace`, `solve`, `rref`, `null`,
`col`, `gramschmidt`, `changebasis`, `diagonalize`, `expm`, `pca`, `eig`, `lu`, `qr`,
`svd` y `transform`. **De geometría:** `segment`,
`line`, `ray`, `circle`, `polygon`, `midpoint`, `center`, `perpendicular`,
`parallel`, `bisector`, `pointon`, `locus`, `sphere`, `cylinder`, `cone`,
`prism`, `pyramid`, los cinco poliedros regulares, `distance`, `angle`, `length`,
`perimeter`, `area` y `volume`. **De datos:** `mean`, `median`, `stdev`, `total`,
`count`, `min`, `max`, `histogram`, `spline`, `interpolate`, `normal`, `binomial`,
`poisson`, `student` y `chisq`. La referencia completa,
con ejemplos que se insertan con un clic, está en **Ayuda** (`F1`).

## Funciones

### Gráficas

- Vistas 2D, 3D y dividida, con perspectiva u ortográfica.
- Espacio abierto: lo finito se dibuja siempre entero y lo infinito sigue a la
  vista y se desvanece a lo lejos. Solo recortan los planos de corte, las
  restricciones `{...}` y los dominios que se escriben en **Estilo**. La caja con
  límites es opcional.
- Puntos notables pulsables, trazado con el ratón y puntos fijados.
- Color por altura, pendiente, curvatura o cualquier fórmula, con mapas aptos para
  daltonismo.
- Curvas de nivel, transparencia correcta entre superficies que se cruzan, sombras de
  contacto y curvas de intersección.
- Sección interactiva, que muestra el corte en 2D, y hasta tres planos de corte.
- Textos anclados a puntos y curvas, con fórmulas y valores.
- Campos con flechas, líneas de corriente y partículas animadas.
- Familias de curvas y superficies a partir de listas.
- Coloreado de dominio de funciones complejas: el tono es el argumento y la luz, el
  módulo.
- Reloj `t` para animar cualquier fórmula, y ángulos en grados o radianes según el
  proyecto.
- Mover un slider no recompila nada: los parámetros viajan a la GPU aparte.

### Geometría

- Los puntos se arrastran en 2D y 3D (con `Mayús`, en vertical) y todo lo que
  depende de ellos se actualiza. Si sus coordenadas usan parámetros, arrastrar los
  cambia; si están sujetos a un objeto, no se separan de él.
- Imán a la rejilla, a los puntos y a los objetos. `Alt` lo suspende.
- Herramientas que construyen con clics rectas, circunferencias, polígonos,
  planos, esferas, cilindros, conos, prismas, pirámides y poliedros regulares.
- Intersecciones entre figuras, tangentes, lugares geométricos y rastros.
- Distancia, ángulo, longitud, perímetro, área y volumen en vivo, exactos cuando
  se puede.

### Cálculo y álgebra

- Derivadas exactas, primitivas comprobadas al derivarlas y simplificación que
  conserva el dominio. **Mostrar pasos** explica derivadas, primitivas y reducción
  de matrices.
- Integrales definidas, también impropias: valor exacto si se conoce la primitiva y
  siempre el numérico, con error estimado y aviso si no convergen.
- Límites, sumas y productos infinitos con su criterio de convergencia, y series de
  Taylor y Fourier.
- Ecuaciones y sistemas de hasta tres incógnitas, con todas las soluciones de una
  región; raíces complejas, extremos e intersecciones.
- Puntos críticos, multiplicadores de Lagrange, descenso por gradiente, integrales
  de línea y superficie, flujo, curvatura, torsión y triedro de Frenet.
- Sumas de Riemann y método de Newton dibujados paso a paso.
- Matrices de hasta 32 × 32, exactas si son racionales: forma escalonada, inversa,
  núcleo, imagen, diagonalización, exponencial y componentes principales. Número de
  condición y sistemas incompatibles o indeterminados.
- Visualización de una transformación lineal, de la identidad a la matriz o por
  los pasos de su SVD.

### Datos

- Tablas editables dentro de la lista, con columnas calculadas (`w_1 = ln(y_1)`).
  Se pegan desde una hoja de cálculo o se importan de CSV, TSV y JSON.
- Cada columna es una lista con nombre que admite cualquier expresión: nubes de
  puntos en 2D y 3D, familias de curvas, medias, histogramas.
- Ajuste por mínimos cuadrados de cualquier modelo, lineal o no
  (Levenberg-Marquardt), con error estándar de cada parámetro, R², residuos y aviso
  si no converge o si los datos no bastan. Otras filas pueden usar lo ajustado.
- Interpolación lineal y con splines, y distribuciones normal, binomial, Poisson,
  t y χ² con la probabilidad sombreada.

### Sistemas dinámicos

- Integración automática: Dormand-Prince 5(4) adaptativo, que pasa a Radau IIA de
  orden 5, implícito y con jacobiana exacta, si el sistema es rígido, y lo indica.
  Los dos métodos y RK4 de paso fijo también se pueden elegir a mano.
- Sucesos: cruces por cero de cualquier función de los estados, marcados sobre la
  solución, que pueden detenerla.
- Secciones de Poincaré con cualquier plano, superficie o instante periódico.
- Retratos de fase con nulclinas y equilibrios clasificados según la
  linealización; un clic añade una trayectoria.
- Series temporales, varias condiciones iniciales, barridos y bifurcaciones.
- Exponentes de Lyapunov con su error estándar, para un sistema o a lo largo de un
  parámetro.
- Cuencas de atracción con sus atractores: puntos, ciclos y atractores extraños.
- Conjuntos de Mandelbrot, de Julia y de Newton de cualquier fórmula, en la GPU.
- **Ecuaciones en derivadas parciales** en 1D y 2D: calor, ondas, advección,
  reacción y difusión, Laplace y Poisson, con valor, derivada o periodicidad en los
  bordes. Se ven como perfil, mapa de color o superficie, y cada solución dice su
  esquema, su límite de estabilidad y su error estimado.
- Lorenz, Rössler, Van der Pol, Lotka-Volterra, péndulos, Duffing, Robertson, dos
  cuerpos, SIR, mapa logístico, calor, cuerda vibrante, Burgers, membrana, Laplace y
  Gray-Scott, listos para usar.

![Conjunto de Mandelbrot en el tema claro](docs/mathaxis-light.png)

### Proyectos y presentación

- Varios proyectos a la vez, en pestañas. Cada uno conserva su historial, su
  simulación y su copia de recuperación.
- **Vistas guardadas**: la cámara, el plano y las filas ocultas, con un nombre.
- **Modo presentación** (`F5`): recorre las vistas a pantalla completa. Se puede girar,
  acercar y reproducir sin que el proyecto cambie.
- Los proyectos, las tablas y los datos se abren soltándolos en la ventana.
- Gestos táctiles: pellizcar para acercarse, dos dedos para desplazarse y girar.
- Preferencias de cifras mostradas, fracciones o decimales, calidad gráfica, tamaño de
  la interfaz, colores distinguibles con daltonismo y alto contraste.

### Exportación

| Formato | Contenido |
| --- | --- |
| STL y OBJ | Superficies en milímetros, una o todas las visibles. Las abiertas se pueden engrosar o cerrar con una base para imprimirlas en 3D |
| 3MF y GLB | Lo mismo con su color, también el que cambia de un punto a otro |
| PNG | De 1× a 8K, con fondo transparente opcional, o al portapapeles |
| SVG | La vista 2D en vectores, con los textos trazados |
| GIF, APNG y secuencia de PNG | Giro de la cámara, barrido de un parámetro o una simulación |
| HTML | Informe con las vistas, las fórmulas, los resultados, los datos y los parámetros, en un solo archivo y sin scripts |
| CSV y JSON | Datos, ajustes con sus residuos, tablas de valores, trayectorias, barridos y matrices |

### Límites conocidos

- La búsqueda de primitivas es por reglas: puede no encontrar una que exista. En ese
  caso lo dice y queda la integral numérica.
- Puede haber hasta 24 proyectos abiertos y 100 vistas guardadas en cada uno.
- Una lista tiene como mucho 1000 elementos y dibuja hasta 200 curvas o 24
  superficies a la vez.
- La variable compleja y la unidad `i` solo existen en las filas `complex:`, donde los
  ángulos van siempre en radianes.
- Una animación dura como mucho 120 segundos y 3600 fotogramas, de hasta 3840 píxeles
  de ancho. El GIF tiene 256 colores por fotograma y no pasa de 50 por segundo.
- Las tablas admiten 32 columnas y 500 000 celdas. En un ajuste no lineal el mínimo
  encontrado puede ser local: conviene mirar la curva y los residuos.
- Las soluciones numéricas de una ecuación se buscan en una región, de −10 a 10 en
  cada variable si no se indica otra.
- Las curvas y superficies implícitas que tocan el cero sin cambiar de signo se
  dibujan cuando la causa se reconoce en la fórmula: potencias pares, valores
  absolutos, cuadrados perfectos aunque estén desarrollados y `sin u = ±1` o
  `cos u = ±1`. En otros casos hay que reescribir la ecuación.
- Las EDP se resuelven con diferencias finitas en un intervalo o un rectángulo. Las
  derivadas terceras y cuartas solo se admiten en 1D, y no hay tratamiento especial de
  las ondas de choque: sin difusión, un frente muy brusco oscila.
- Los atractores se buscan siguiendo soluciones de la zona visible: una cuenca muy
  pequeña puede pasar inadvertida.
- Un fractal se puede ampliar hasta unas 10¹³ veces. A partir de unas 10⁵ lo calcula la
  CPU, más despacio.
- La GPU calcula en precisión simple. Con un zoom muy profundo en 3D las
  superficies pasan a calcularse en la CPU, con menos detalle, y el visor lo indica.

## Atajos

| Atajo | Acción |
| --- | --- |
| `Ctrl+K` | Buscar acciones, expresiones y ejemplos |
| `Ctrl+N` / `Ctrl+O` | Nuevo / abrir |
| `Ctrl+S` / `Ctrl+Mayús+S` | Guardar / guardar como |
| `Ctrl+W` | Cerrar el proyecto |
| `Ctrl+Tab` / `Ctrl+Mayús+Tab` | Proyecto siguiente / anterior |
| `Ctrl+Z` / `Ctrl+Y` | Deshacer / rehacer |
| `Ctrl+D` | Duplicar la expresión |
| `Ctrl+E` | Exportar la malla |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Vista 2D / 3D / dividida |
| `Ctrl+B` / `Ctrl+I` / `Ctrl+J` | Expresiones / inspector / panel inferior |
| `Ctrl+F1` | Plegar la cinta |
| `F` / `Mayús+F` | Encuadrar todo / la selección, con el visor enfocado |
| `Espacio` | Reproducir, con el visor enfocado |
| `F1` / `F11` | Sintaxis / pantalla completa |
| `F5` | Presentar las vistas guardadas. `→` y `←` las recorren, `P` reproduce y `Esc` termina |

## Servidor MCP

MathAxis incluye un servidor [MCP](https://modelcontextprotocol.io) para que los
clientes MCP compatibles calculen y controlen la ventana. Escucha solo en
`127.0.0.1`; el puerto, un token opcional, las carpetas permitidas y su activación
se configuran desde el indicador **MCP** de la barra superior, donde también se
copia la configuración con un clic.

**Streamable HTTP**

```json
{
  "mcpServers": {
    "mathaxis": {
      "type": "http",
      "url": "http://127.0.0.1:47851/mcp"
    }
  }
}
```

**stdio**, mediante el puente `mathaxis-mcp.exe`. MathAxis debe estar abierto:

```json
{
  "mcpServers": {
    "mathaxis": {
      "command": "C:\\Program Files\\MathAxis\\mathaxis-mcp.exe",
      "args": []
    }
  }
}
```

Los cambios se ven en vivo, quedan en la pestaña **Registro MCP** y se deshacen con
`Ctrl+Z`.

| Grupo | Herramientas |
| --- | --- |
| Escena | `get_scene`, `add_expression`, `update_expression`, `remove_expression`, `set_visibility`, `set_parameter`, `animate_parameter`, `set_clock`, `set_angle_unit`, `resample`, `to_latex` |
| Geometría | `construct`, `move_point` |
| Cálculo | `evaluate`, `differentiate`, `simplify`, `taylor_series`, `integrate`, `integrate_symbolic`, `limit`, `series`, `solve`, `find_features`, `linear_algebra` |
| Dinámica | `simulate_ode`, `phase_portrait`, `bifurcation`, `poincare_section`, `lyapunov`, `basins`, `solve_pde` |
| Datos | `import_data`, `fit_model` |
| Vista | `set_view`, `set_space_mode`, `fit_view`, `set_camera`, `set_clip_plane`, `set_section`, `save_view`, `show_view`, `remove_view`, `present`, `capture_view` |
| Exportación | `export_image`, `export_animation`, `export_mesh`, `export_data`, `export_report` |
| Proyecto | `new_project`, `open_project`, `save_project`, `list_projects`, `switch_project`, `close_project`, `load_example`, `batch`, `undo`, `redo` |

## Compilar desde el código

Necesitas [Rust](https://rustup.rs) estable y, en Windows, las Build Tools de
Visual Studio con C++.

```powershell
git clone https://github.com/miguelserrac/MathAxis.git
cd MathAxis
cargo build --release --workspace
```

Los ejecutables quedan en `target\release`. Para generar el instalador, copia
`MathAxis.exe`, `mathaxis-mcp.exe`, `LICENSE` y `README.md` en `dist` y compila
`installer\MathAxis.iss` con Inno Setup 6.

| Crate | Contenido |
| --- | --- |
| `mathaxis-core` | Lenguaje, cálculo simbólico, evaluación, documento y proyectos |
| `mathaxis-numeric` | Integrales, raíces, álgebra lineal y ecuaciones diferenciales |
| `mathaxis-geometry` | Curvas, superficies, contornos y mallas |
| `mathaxis-render` | Dibujo con `wgpu` y sombreadores por expresión |
| `mathaxis-mcp` | Estado compartido, servidor MCP y puente stdio |
| `mathaxis-app` | Interfaz de escritorio |

Comprobaciones previas a un cambio:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Un proyecto también se puede dibujar sin abrir la ventana:

```powershell
MathAxis.exe --captura proyecto.mathaxis imagen.png
```

## Privacidad y seguridad

MathAxis no envía datos ni comprueba actualizaciones. El modelo de seguridad y la
forma de comunicar vulnerabilidades están en [SECURITY.md](SECURITY.md).

## Autor y licencia

Creado por **Miguel Serra Cortés** ([@miguelserrac](https://github.com/miguelserrac)).
Publicado con licencia [MIT](LICENSE). Para citarlo, usa [CITATION.cff](CITATION.cff).
