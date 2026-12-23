//! Borrowed resident callback bridge; no cold function/data pointer is retained.
enum Slot<F,R>{Pending(F),Done(R),Spent}
/// Runs `call` once inside `invoke`, which receives a type-erased callback. One slot (not an option, an output and a flag) keeps the code that
/// every call site instantiates small: this bridge is instantiated for each of the resident image's admitted calls.
#[inline(always)]
pub fn run<R,E>(call:impl FnOnce()->R,
    invoke:impl FnOnce(&mut dyn FnMut())->Result<(),E>,invalid:E)->Result<R,E>{
    let mut slot=Slot::<_,R>::Pending(call);
    invoke(&mut ||{
        if let Slot::Pending(call)=core::mem::replace(&mut slot,Slot::Spent){slot=Slot::Done(call());}
    })?;
    match slot{Slot::Done(output)=>Ok(output),_=>Err(invalid)}
}
#[cfg(test)]mod tests{
    use super::*;
    #[derive(Debug,PartialEq)]enum Error{Missing,Metadata}
    #[test]fn missing_or_invalid_admission_never_executes(){
        for error in [Error::Missing,Error::Metadata]{
            let mut calls=0;
            let result=run(||{calls+=1;42},|_|Err(error),Error::Metadata);
            assert!(result.is_err());assert_eq!(calls,0);
        }
    }
    #[test]fn owned_typed_result_returns_after_callback_scope(){
        let mut executed=0;let mut retired=false;
        let result=run(||{executed+=1;[1u16,2,3]},|callback|{
            callback();retired=true;Ok::<_,Error>(())
        },Error::Metadata);
        assert_eq!(result,Ok([1,2,3]));assert!(retired);assert_eq!(executed,1);
    }
    #[test]fn callback_is_once_only_and_missing_result_is_error(){
        let mut calls=0;
        let result=run(||{calls+=1;7},|callback|{
            callback();callback();Ok::<_,Error>(())
        },Error::Metadata);
        assert_eq!(result,Err(Error::Metadata));assert_eq!(calls,1);
        assert_eq!(run(||7,|_|Ok::<_,Error>(()),Error::Metadata),Err(Error::Metadata));
    }
}
