const startButton=document.querySelector("#startButton");
const stopButton=document.querySelector("#stopButton");
const sessionTitle=document.querySelector("#sessionTitle");
const sessionStatus=document.querySelector("#sessionStatus");
const sessionMessage=document.querySelector("#sessionMessage");
const progress=document.querySelector("#progress");
const latency=document.querySelector("#latency");
let timer=null;let value=0;
function setRunning(running){
  startButton.disabled=running;stopButton.disabled=!running;
  sessionTitle.textContent=running?"Processing":"Not running";
  sessionStatus.textContent=running?"Running":"Idle";
  sessionStatus.classList.toggle("running",running);
  sessionMessage.textContent=running?"Audio pipeline is active. Processing locally.":"Start a session to begin processing audio.";
}
startButton.addEventListener("click",()=>{
  setRunning(true);value=0;clearInterval(timer);
  timer=setInterval(()=>{value=(value+7)%101;progress.style.width=value+"%";latency.textContent=Math.round(18+Math.random()*8)+" ms"},180);
});
stopButton.addEventListener("click",()=>{
  clearInterval(timer);progress.style.width="0";latency.textContent="— ms";setRunning(false);
});
