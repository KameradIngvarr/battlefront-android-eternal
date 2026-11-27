self.onmessage = ({ data }) => {
  new Uint8Array(data)[0] += 1;
  self.postMessage(data, [data]);
};
