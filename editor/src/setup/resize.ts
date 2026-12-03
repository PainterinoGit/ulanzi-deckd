/** The picture cut to fill w × h (centred), as a data address of the given type. */
export async function cover(file: File, w: number, h: number, type: string): Promise<string> {
  const picture = await createImageBitmap(file);
  const canvas = Object.assign(document.createElement("canvas"), { width: w, height: h });
  const scale = Math.max(w / picture.width, h / picture.height);
  canvas.getContext("2d")!.drawImage(picture, (w - picture.width * scale) / 2, (h - picture.height * scale) / 2, picture.width * scale, picture.height * scale);
  picture.close();
  return canvas.toDataURL(type, 0.85);
}
