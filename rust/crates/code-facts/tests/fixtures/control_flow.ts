function classify(value: number, limit: number): string {
  let out = "";
  if (value > limit) {
    out = "high";
  } else {
    out = "low";
  }
  let index = 0;
  while (index < value) {
    index += 1;
    if (index === 2) {
      continue;
    }
    if (index > limit) {
      break;
    }
  }
  for (let i = 0; i < limit; i++) {
    out = out + "x";
  }
  for (const item of [1, 2, 3]) {
    out = item.toString();
  }
  try {
    if (value < 0) {
      throw new Error("negative");
    }
  } catch (err) {
    out = err.message;
  } finally {
    out = out.trim();
  }
  return out;
}
