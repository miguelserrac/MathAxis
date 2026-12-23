# Seguridad

## Versiones con soporte

Solo la última versión publicada recibe correcciones de seguridad.

## Comunicar una vulnerabilidad

Escribe a **miseco.usa@gmail.com** con el asunto `MathAxis: seguridad`, o usa
[Security → Report a vulnerability](https://github.com/miguelserrac/MathAxis/security/advisories/new).
No abras una incidencia pública hasta que haya una corrección. Incluye la
versión, los pasos para reproducir el problema y, si es posible, un proyecto
mínimo.

## Modelo de seguridad

- **Sin conexión.** La aplicación no envía datos ni telemetría, no busca
  actualizaciones y no consulta servicios externos.
- **Servidor MCP local.** Escucha exclusivamente en `127.0.0.1`, valida las
  cabeceras `Host` y `Origin` y admite un token Bearer opcional. Cualquier
  programa de tu equipo puede conectarse si no defines un token: actívalo en
  equipos compartidos o desactiva el servidor en su diálogo.
- **Archivos del cliente MCP.** Las herramientas de proyecto y exportación leen
  y escriben con los permisos de tu usuario. Solo aceptan rutas locales
  absolutas, sin `..` ni rutas de red; no sobrescriben sin `overwrite: true` y se
  pueden limitar a las carpetas que elijas en el diálogo del servidor.
- **Límites.** El tamaño de las peticiones, la resolución de las imágenes, los
  pasos de cálculo y el tiempo de cada herramienta están acotados, y las
  llamadas se pueden cancelar.
- **Archivos de proyecto.** Un `.mathaxis` es JSON sin código ejecutable y se
  valida al abrirse. Las expresiones se interpretan con una gramática propia.
