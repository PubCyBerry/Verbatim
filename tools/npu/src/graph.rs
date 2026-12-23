//! 크기가 고정된 ONNX 그래프를 만든다.
//!
//! [`Value`]로 식을 쓰면 그 계산을 하는 노드가 그래프에 더해진다.

use std::{cell::RefCell, fs, ops, path::Path};

use anyhow::{Context, Result};
use prost::Message;
use tract_onnx::pb::{
    AttributeProto, GraphProto, ModelProto, NodeProto, OperatorSetIdProto, StringStringEntryProto, TensorProto,
    TensorShapeProto, TypeProto, ValueInfoProto,
    attribute_proto::AttributeType,
    tensor_proto::{DataLocation, DataType},
    tensor_shape_proto::{Dimension, dimension},
    type_proto,
};

use crate::gguf::Tensor;

const IR_VERSION: i64 = 8;
const OPSET: i64 = 17;

/// 크기가 이 이상인 상수는 가중치 파일에 둔다. 그래프 파일의 형식인 protobuf는 2 GB를 넘을 수 없다.
const EXTERNAL_BYTES: usize = 1024;

pub struct Graph {
    name: String,
    proto: RefCell<GraphProto>,
    /// 값의 이름. [`Value`]는 여기서의 순번을 갖는다.
    names: RefCell<Vec<String>>,
    /// 가중치 파일의 내용.
    weights: RefCell<Vec<u8>>,
}

/// 그래프 안의 값 하나.
#[derive(Clone, Copy)]
pub struct Value<'g> {
    graph: &'g Graph,
    id: usize,
}

/// convolution의 설정. 앞의 것이 세로, 뒤의 것이 가로다.
#[derive(Clone, Copy)]
pub struct Conv {
    pub stride: usize,
    pub pad: [usize; 2],
    pub groups: usize,
    pub dilation: usize,
}

impl Default for Conv {
    fn default() -> Self {
        Self { stride: 1, pad: [0, 0], groups: 1, dilation: 1 }
    }
}

impl Graph {
    /// `name`은 그래프의 이름이자 파일의 이름이다.
    pub fn new(name: &str) -> Self {
        let proto = GraphProto { name: name.to_owned(), ..Default::default() };
        Self { name: name.to_owned(), proto: proto.into(), names: RefCell::default(), weights: RefCell::default() }
    }

    pub fn input(&self, name: &str, shape: &[usize]) -> Value<'_> {
        self.proto.borrow_mut().input.push(describe(name, DataType::Float, shape));
        self.value(name.to_owned())
    }

    /// 정수 입력.
    pub fn indices(&self, name: &str, shape: &[usize]) -> Value<'_> {
        self.proto.borrow_mut().input.push(describe(name, DataType::Int32, shape));
        self.value(name.to_owned())
    }

    pub fn output(&self, name: &str, shape: &[usize], value: Value<'_>) {
        self.give(name, DataType::Float, shape, value);
    }

    /// 정수 출력. ONNX에서 순번을 내는 연산의 자료형은 int64다.
    pub fn output_indices(&self, name: &str, shape: &[usize], value: Value<'_>) {
        self.give(name, DataType::Int64, shape, value);
    }

    fn give(&self, name: &str, data_type: DataType, shape: &[usize], value: Value<'_>) {
        let input = vec![value.name()];
        let node =
            NodeProto { op_type: "Identity".to_owned(), input, output: vec![name.to_owned()], ..Default::default() };
        let mut proto = self.proto.borrow_mut();
        proto.node.push(node);
        proto.output.push(describe(name, data_type, shape));
    }

    pub fn tensor(&self, tensor: &Tensor) -> Value<'_> {
        self.constant(DataType::Float, &tensor.shape, tensor.values.iter().flat_map(|v| v.to_le_bytes()).collect())
    }

    fn scalar(&self, value: f32) -> Value<'_> {
        self.tensor(&Tensor::new(&[1], vec![value]))
    }

    fn sizes(&self, sizes: &[usize]) -> Value<'_> {
        let bytes = sizes.iter().flat_map(|&size| (size as i64).to_le_bytes()).collect();
        self.constant(DataType::Int64, &[sizes.len()], bytes)
    }

    fn constant(&self, data_type: DataType, shape: &[usize], bytes: Vec<u8>) -> Value<'_> {
        let value = self.value(format!("constant_{}", self.names.borrow().len()));
        let mut proto =
            TensorProto { name: value.name(), dims: ints(shape), data_type: data_type.into(), ..Default::default() };
        if bytes.len() < EXTERNAL_BYTES {
            proto.raw_data = bytes;
        } else {
            let mut weights = self.weights.borrow_mut();
            let entries = [
                ("location", self.weights_file()),
                ("offset", weights.len().to_string()),
                ("length", bytes.len().to_string()),
            ];
            proto.data_location = Some(DataLocation::External.into());
            proto.external_data =
                entries.map(|(key, value)| StringStringEntryProto { key: key.to_owned(), value }).to_vec();
            weights.extend(bytes);
        }
        self.proto.borrow_mut().initializer.push(proto);
        value
    }

    fn node<const N: usize>(
        &self,
        kind: &str,
        inputs: &[Value<'_>],
        attributes: Vec<AttributeProto>,
    ) -> [Value<'_>; N] {
        let id = self.names.borrow().len();
        let outputs = std::array::from_fn(|i| self.value(format!("{}_{}", kind.to_lowercase(), id + i)));
        self.proto.borrow_mut().node.push(NodeProto {
            op_type: kind.to_owned(),
            input: inputs.iter().map(|value| value.name()).collect(),
            output: outputs.iter().map(|value| value.name()).collect(),
            attribute: attributes,
            ..Default::default()
        });
        outputs
    }

    fn value(&self, name: String) -> Value<'_> {
        let mut names = self.names.borrow_mut();
        names.push(name);
        Value { graph: self, id: names.len() - 1 }
    }

    fn weights_file(&self) -> String {
        format!("{}.data", self.name)
    }

    /// 그래프 파일과 가중치 파일을 쓴다.
    pub fn save(self, dir: &Path) -> Result<()> {
        let weights = dir.join(self.weights_file());
        let model = ModelProto {
            ir_version: IR_VERSION,
            opset_import: vec![OperatorSetIdProto { version: OPSET, ..Default::default() }],
            producer_name: "verbatim".to_owned(),
            graph: Some(self.proto.into_inner()),
            ..Default::default()
        };
        fs::create_dir_all(dir)?;
        fs::write(&weights, self.weights.into_inner()).with_context(|| weights.display().to_string())?;
        fs::write(dir.join(format!("{}.onnx", self.name)), model.encode_to_vec())?;
        Ok(())
    }
}

impl<'g> Value<'g> {
    fn name(self) -> String {
        self.graph.names.borrow()[self.id].clone()
    }

    pub fn graph(self) -> &'g Graph {
        self.graph
    }

    fn op(self, kind: &str, others: &[Self], attributes: Vec<AttributeProto>) -> Self {
        let [output] = self.graph.node(kind, &[&[self], others].concat(), attributes);
        output
    }

    pub fn abs(self) -> Self {
        self.op("Abs", &[], vec![])
    }

    pub fn sqrt(self) -> Self {
        self.op("Sqrt", &[], vec![])
    }

    pub fn sigmoid(self) -> Self {
        self.op("Sigmoid", &[], vec![])
    }

    pub fn relu(self) -> Self {
        self.op("Relu", &[], vec![])
    }

    pub fn erf(self) -> Self {
        self.op("Erf", &[], vec![])
    }

    pub fn clip(self, low: f32, high: f32) -> Self {
        self.op("Clip", &[self.graph.scalar(low), self.graph.scalar(high)], vec![])
    }

    /// `axis`의 최댓값과 평균. 그 축의 길이는 1이 된다.
    pub fn max(self, axis: usize) -> Self {
        self.op("ReduceMax", &[], vec![int_list("axes", &[axis]), int("keepdims", 1)])
    }

    pub fn mean(self, axis: usize) -> Self {
        self.op("ReduceMean", &[], vec![int_list("axes", &[axis]), int("keepdims", 1)])
    }

    /// `axis`에서 가장 큰 값의 순번. 그 축은 없어진다.
    pub fn argmax(self, axis: usize) -> Self {
        self.op("ArgMax", &[], vec![int("axis", axis), int("keepdims", 0)])
    }

    /// 첫 축에서 `indices`가 가리키는 행.
    pub fn gather(self, indices: Self) -> Self {
        self.op("Gather", &[indices], vec![int("axis", 0)])
    }

    pub fn softmax(self, axis: usize) -> Self {
        self.op("Softmax", &[], vec![int("axis", axis)])
    }

    pub fn matmul(self, other: Self) -> Self {
        self.op("MatMul", &[other], vec![])
    }

    pub fn reshape(self, shape: &[usize]) -> Self {
        self.op("Reshape", &[self.graph.sizes(shape)], vec![])
    }

    pub fn transpose(self, axes: &[usize]) -> Self {
        self.op("Transpose", &[], vec![int_list("perm", axes)])
    }

    /// 뒤를 0으로 채워 축마다 `counts`만큼 늘린다.
    pub fn pad_end(self, counts: &[usize]) -> Self {
        let pads = [&vec![0; counts.len()], counts].concat();
        let mode = AttributeProto {
            name: "mode".to_owned(),
            r#type: AttributeType::String.into(),
            s: b"constant".to_vec(),
            ..Default::default()
        };
        self.op("Pad", &[self.graph.sizes(&pads)], vec![mode])
    }

    /// `axis`를 같은 길이로 나눈다.
    pub fn split<const N: usize>(self, axis: usize) -> [Self; N] {
        self.graph.node("Split", &[self], vec![int("axis", axis)])
    }

    pub fn concat(self, other: Self, axis: usize) -> Self {
        self.op("Concat", &[other], vec![int("axis", axis)])
    }

    /// F16으로 반올림한다.
    pub fn round_to_f16(self) -> Self {
        let cast = |value: Self, to: DataType| value.op("Cast", &[], vec![int("to", to as usize)]);
        cast(cast(self, DataType::Float16), DataType::Float)
    }

    /// `[1, 입력 채널, 세로, 가로]`에 `weight` `[출력 채널, 입력 채널, 세로, 가로]`의 convolution을 적용한다.
    pub fn conv(self, weight: Tensor, bias: Option<Tensor>, Conv { stride, pad, groups, dilation }: Conv) -> Self {
        let mut attributes = Vec::new();
        if stride != 1 {
            attributes.push(int_list("strides", &[stride; 2]));
        }
        if pad != [0, 0] {
            attributes.push(int_list("pads", &[pad, pad].concat()));
        }
        if dilation != 1 {
            attributes.push(int_list("dilations", &[dilation; 2]));
        }
        if groups != 1 {
            attributes.push(int("group", groups));
        }
        let parameters: Vec<Self> = [Some(weight), bias].iter().flatten().map(|t| self.graph.tensor(t)).collect();
        self.op("Conv", &parameters, attributes)
    }

    /// `[1, 입력 채널, 1, 시간]`에 torch Linear의 가중치 `[출력 채널, 입력 채널]`을 적용한다.
    pub fn linear(self, weight: Tensor, bias: Option<Tensor>) -> Self {
        let shape = [weight.shape[0], weight.shape[1], 1, 1];
        self.conv(weight.reshape(&shape), bias, Conv::default())
    }
}

macro_rules! arithmetic {
    ($($trait:ident $method:ident $kind:literal),*) => {$(
        impl ops::$trait for Value<'_> {
            type Output = Self;
            fn $method(self, other: Self) -> Self {
                self.op($kind, &[other], vec![])
            }
        }
        impl ops::$trait<f32> for Value<'_> {
            type Output = Self;
            fn $method(self, other: f32) -> Self {
                self.op($kind, &[self.graph.scalar(other)], vec![])
            }
        }
        impl<'g> ops::$trait<Value<'g>> for f32 {
            type Output = Value<'g>;
            fn $method(self, other: Value<'g>) -> Value<'g> {
                other.graph.scalar(self).op($kind, &[other], vec![])
            }
        }
    )*};
}

arithmetic!(Add add "Add", Sub sub "Sub", Mul mul "Mul", Div div "Div");

impl ops::Neg for Value<'_> {
    type Output = Self;
    fn neg(self) -> Self {
        self.op("Neg", &[], vec![])
    }
}

fn describe(name: &str, data_type: DataType, shape: &[usize]) -> ValueInfoProto {
    let dim = |&size: &usize| Dimension { value: Some(dimension::Value::DimValue(size as i64)), ..Default::default() };
    let shape = TensorShapeProto { dim: shape.iter().map(dim).collect() };
    let tensor = type_proto::Tensor { elem_type: data_type.into(), shape: Some(shape) };
    let r#type = TypeProto { value: Some(type_proto::Value::TensorType(tensor)), ..Default::default() };
    ValueInfoProto { name: name.to_owned(), r#type: Some(r#type), ..Default::default() }
}

fn int(name: &str, value: usize) -> AttributeProto {
    let r#type = AttributeType::Int.into();
    AttributeProto { name: name.to_owned(), r#type, i: value as i64, ..Default::default() }
}

fn int_list(name: &str, values: &[usize]) -> AttributeProto {
    let r#type = AttributeType::Ints.into();
    AttributeProto { name: name.to_owned(), r#type, ints: ints(values), ..Default::default() }
}

fn ints(values: &[usize]) -> Vec<i64> {
    values.iter().map(|&value| value as i64).collect()
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::check;

    /// 입력 하나를 받는 식을 그래프로 만들어 실행한다.
    pub fn evaluate(input: &Tensor, build: impl Fn(Value<'_>) -> Value<'_>) -> Vec<f32> {
        let graph = Graph::new("test");
        graph.output("y", &[], build(graph.input("x", &input.shape)));
        let dir = tempfile::tempdir().unwrap();
        graph.save(dir.path()).unwrap();
        let inputs = HashMap::from([("x".to_owned(), input.values.clone())]);
        check::run(&dir.path().join("test.onnx"), &inputs, |_, _| ()).unwrap().remove("y").unwrap()
    }

    #[test]
    fn expressions_become_nodes_that_compute_them() {
        let x = Tensor::new(&[1, 2, 1, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(evaluate(&x, |x| 2.0 - x * x / 4.0), [1.75, 1.0, -0.25, -2.0, -4.25, -7.0]);
        assert_eq!(evaluate(&x, |x| x.max(1) - x.mean(1)), [1.5; 3]);
        assert_eq!(
            evaluate(&x, |x| -x.reshape(&[1, 3, 2]).transpose(&[0, 2, 1])),
            [-1.0, -3.0, -5.0, -2.0, -4.0, -6.0]
        );
        assert_eq!(evaluate(&x, |x| x.pad_end(&[0, 0, 0, 1])), [1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 6.0, 0.0]);
        fn swapped(x: Value<'_>) -> Value<'_> {
            let [first, second] = x.split(1);
            second.concat(first, 1)
        }
        assert_eq!(evaluate(&x, swapped), [4.0, 5.0, 6.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn large_weights_are_kept_in_their_own_file() {
        let x = Tensor::new(&[1, 1, 1, 2], vec![1.0, -2.0]);
        let weight = Tensor::new(&[300, 1], (0..300).map(|i| i as f32).collect());
        let bias = Tensor::new(&[300], vec![0.5; 300]);
        let y = evaluate(&x, |x| x.linear(weight.clone(), Some(bias.clone())));
        assert_eq!([y[0], y[1], y[598], y[599]], [0.5, 0.5, 299.5, -597.5]);
    }
}
