const root = 10;

function outer(alpha: number, beta: string): number {
  let value = alpha + root;
  {
    const value = 5;
    let inner = value + root;
    beta = beta + "x";
  }
  const { first, second: renamed } = { first: 1, second: 2 };
  const [head, , tail] = [1, 2, 3];
  value += first + renamed + head + tail;
  return value;
}

const arrow = (left, right) => left + right + root;
const single = item => item * 2;
const result = outer(1, "a") + arrow(2, 3) + single(4) + missingGlobal;
