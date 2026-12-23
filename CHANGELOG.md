# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [Sin publicar]

### Corregido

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
