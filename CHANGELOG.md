# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [Sin publicar]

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
- MCP: `construct` y `move_point`; `trail` en el estilo.
- Integrador implícito **Radau IIA** de orden 5, adaptativo y con jacobiana
  simbólica, para sistemas rígidos. El modo **Automático** pasa a él cuando hace
  falta y lo indica.
- **Sucesos**: cruces por cero de funciones de los estados, que se marcan y pueden
  detener la solución.
- **Secciones de Poincaré** en 2D y 3D.
- Sistemas preparados: Duffing, Robertson y Van der Pol rígido.
- MCP: `poincare_section`; `events` y los métodos `radau` y `auto` en
  `simulate_ode`.
- MCP: `set_space_mode` y `fit_view`; `target` en `set_camera`, `fit` en
  `capture_view`, `region` en `export_mesh` y `domain` en el estilo.

### Cambiado

- Los arcos de valores notables son exactos: `acos(√2/2)` es `π/4`.
- Las palabras de geometría, como `area` o `line`, quedan reservadas. Los
  proyectos anteriores que las usaban como nombres se convierten al abrirlos.
- El método de integración predeterminado es el automático. En los sistemas que no
  son rígidos da los mismos resultados que Dormand-Prince.
- Los proyectos usan `schema_version: 2`. Los de la versión 1 se convierten al
  abrirlos: con los límites de fábrica pasan a espacio abierto y con límites
  propios conservan su caja.

### Corregido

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

[0.1.0]: https://github.com/miguelserrac/MathAxis/releases/tag/v0.1.0
